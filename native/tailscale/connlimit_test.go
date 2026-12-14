package main

import (
	"errors"
	"net"
	"net/netip"
	"testing"
)

// pipeListener hands out in-memory connections with test-chosen remote addresses.
type pipeListener struct{ conns chan net.Conn }

func (p *pipeListener) Accept() (net.Conn, error) {
	conn, ok := <-p.conns
	if !ok {
		return nil, errors.New("closed")
	}
	return conn, nil
}
func (p *pipeListener) Close() error   { return nil }
func (p *pipeListener) Addr() net.Addr { return &net.TCPAddr{} }

type sourceConn struct {
	net.Conn
	remote net.Addr
	closed chan struct{}
}

func (c sourceConn) RemoteAddr() net.Addr { return c.remote }
func (c sourceConn) Close() error {
	select {
	case c.closed <- struct{}{}:
	default:
	}
	return c.Conn.Close()
}

// dial queues a connection and returns a channel that fires when it is closed.
func dial(t *testing.T, p *pipeListener, address string) chan struct{} {
	t.Helper()
	server, client := net.Pipe()
	t.Cleanup(func() { _ = client.Close() })
	closed := make(chan struct{}, 1)
	p.conns <- sourceConn{Conn: server, remote: net.TCPAddrFromAddrPort(netip.MustParseAddrPort(address)), closed: closed}
	return closed
}

func TestTailnetListenerCapsEachSourceAndTheTotal(t *testing.T) {
	inner := &pipeListener{conns: make(chan net.Conn, 16)}
	listener := limitListener(inner, 3, 2)
	accept := func() net.Conn {
		t.Helper()
		conn, err := listener.Accept()
		if err != nil {
			t.Fatal(err)
		}
		return conn
	}
	dial(t, inner, "100.64.0.1:1000")
	first := accept()
	dial(t, inner, "100.64.0.1:1001")
	accept()
	// A third connection from the same peer is dropped; another peer still gets in.
	flooded := dial(t, inner, "100.64.0.1:1002")
	dial(t, inner, "100.64.0.2:1000")
	if conn := accept(); conn.RemoteAddr().String() != "100.64.0.2:1000" {
		t.Fatalf("accepted %v", conn.RemoteAddr())
	}
	<-flooded

	// Every slot is taken: a new source is dropped until one closes.
	accepted := make(chan net.Conn)
	go func() {
		conn, err := listener.Accept()
		if err != nil {
			conn = nil
		}
		accepted <- conn
	}()
	<-dial(t, inner, "100.64.0.3:1000")
	// Closing twice must release the slot once.
	_ = first.Close()
	_ = first.Close()
	dial(t, inner, "100.64.0.1:1003")
	if conn := <-accepted; conn == nil || conn.RemoteAddr().String() != "100.64.0.1:1003" {
		t.Fatal("released slot was not reused")
	}
	full := dial(t, inner, "100.64.0.4:1000")
	close(inner.conns)
	if _, err := listener.Accept(); err == nil {
		t.Fatal("accepted a connection over the global cap")
	}
	<-full
}
