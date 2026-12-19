package mobile

import (
	"context"
	"errors"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"sync/atomic"
	"testing"

	"shellfox.local/tailscale-helper/peerhttp"
)

// The failure the native transports see, as Send reports it.
func failureOf(t *testing.T, err error) (string, bool) {
	t.Helper()
	var failed *requestError
	if !errors.As(err, &failed) {
		t.Fatalf("untyped failure: %v", err)
	}
	return failed.code, failed.sent
}

func TestFailureSaysWhetherThePeerCanHaveSeenTheRequest(t *testing.T) {
	offline := testNetwork()
	for _, peer := range offline.status.Peer {
		peer.Online = false
	}
	broken := testNetwork()
	broken.err = errors.New("status read failed")
	refused := func(context.Context, string, string) (net.Conn, error) { return nil, errors.New("connection refused") }
	for _, tc := range []struct {
		name   string
		client peerClient
		code   string
	}{
		{"network", broken, "network"},
		{"peer", offline, "peer"},
		{"connect", testNetwork(), "connect"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			_, err := statusRequest(context.Background(), tc.client, refused, "/v1/request", "{}")
			if code, sent := failureOf(t, err); code != tc.code || sent {
				t.Fatalf("got %s sent=%v", code, sent)
			}
		})
	}
	t.Run("lost after sending", func(t *testing.T) {
		var calls atomic.Int32
		server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			_, _ = io.Copy(io.Discard, r.Body)
			calls.Add(1)
			connection, _, err := w.(http.Hijacker).Hijack()
			if err == nil {
				_ = connection.Close()
			}
		}))
		defer server.Close()
		_, err := statusRequest(context.Background(), testNetwork(), localStatusDial(server), "/v1/request", "{}")
		if code, sent := failureOf(t, err); code != "unavailable" || !sent || calls.Load() != 1 {
			t.Fatalf("got %s sent=%v after %d calls", code, sent, calls.Load())
		}
	})
	t.Run("busy", func(t *testing.T) {
		n := &node{requests: make(chan struct{}, 1), polls: make(chan struct{}, 1)}
		release, err := n.admit("/v1/request")
		if err != nil {
			t.Fatal(err)
		}
		defer release()
		_, err = n.admit("/v1/request")
		if code, sent := failureOf(t, err); code != "busy" || sent {
			t.Fatalf("got %s sent=%v", code, sent)
		}
	})
}

func TestClientRetiresIdleSocketsBeforeTheHelper(t *testing.T) {
	if peerhttp.ClientIdleTimeout >= peerhttp.ServerIdleTimeout {
		t.Fatal("a reused socket could be one the helper is closing")
	}
}
