// Package peerhttp holds the keep-alive timing that the helper's tailnet
// listener and the mobile client must agree on.
package peerhttp

import "time"

// ServerIdleTimeout is how long the helper keeps a peer's idle connection.
const ServerIdleTimeout = 5 * time.Second

// ClientIdleTimeout retires an idle connection on the client well before the
// helper does. The client then closes first: it never sends a request into a
// socket the helper is closing, and the TIME_WAIT stays on the client, where a
// reused port cannot stall the helper's listener.
const ClientIdleTimeout = 3 * time.Second
