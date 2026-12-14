package main

import (
	"net"
	"net/netip"
	"sync"
)

// The tailnet listener buffers up to bodyLimit per request before the host
// checks approval, so any device of the same user could otherwise hold an
// unbounded number of buffers. The global cap matches the host backend's 64
// loopback connections. The per-source cap fits one view's 8 requests and its
// poll plus a second view on the same device; sources are tailnet addresses,
// so a dual-stack device gets the cap once per address family.
const (
	tailnetConnectionLimit = 64
	sourceConnectionLimit  = 16
)

// limitedListener closes connections over either cap at once instead of
// queueing them, so a full source never delays other devices.
type limitedListener struct {
	net.Listener
	global, perSource int

	mu      sync.Mutex
	total   int
	sources map[netip.Addr]int
}

func limitListener(listener net.Listener, global, perSource int) net.Listener {
	return &limitedListener{Listener: listener, global: global, perSource: perSource, sources: map[netip.Addr]int{}}
}

func (l *limitedListener) Accept() (net.Conn, error) {
	for {
		conn, err := l.Listener.Accept()
		if err != nil {
			return nil, err
		}
		// An unparsable address shares the zero-address bucket and its cap.
		source := netip.Addr{}
		if address, err := netip.ParseAddrPort(conn.RemoteAddr().String()); err == nil {
			source = address.Addr().Unmap()
		}
		if l.acquire(source) {
			return &limitedConn{Conn: conn, release: func() { l.release(source) }}, nil
		}
		_ = conn.Close()
	}
}

func (l *limitedListener) acquire(source netip.Addr) bool {
	l.mu.Lock()
	defer l.mu.Unlock()
	if l.total >= l.global || l.sources[source] >= l.perSource {
		return false
	}
	l.total++
	l.sources[source]++
	return true
}

func (l *limitedListener) release(source netip.Addr) {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.total--
	if l.sources[source]--; l.sources[source] == 0 {
		delete(l.sources, source)
	}
}

type limitedConn struct {
	net.Conn
	once    sync.Once
	release func()
}

func (c *limitedConn) Close() error {
	err := c.Conn.Close()
	c.once.Do(c.release)
	return err
}
