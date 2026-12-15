package main

// party.go is the client for Koushin's watch party relay (see relay/).
//
// The host's Koushin sends what it is playing to a small relay on Cloudflare,
// which forwards it to everyone in the same room. Everyone connects out to
// the relay, so nobody needs port forwarding. This file has no Windows-only
// code; the tray and presence glue lives in watchparty.go.

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"math"
	"net/http"
	"net/url"
	"strings"
	"sync"
	"time"

	"github.com/coder/websocket"
)

const (
	// partyHeartbeat is how often the host re-sends its state while playing,
	// so viewers' progress bars stay accurate even without events.
	partyHeartbeat = 30 * time.Second
	// partySeekThreshold is how far (seconds) playback may drift from where
	// viewers expect it before it counts as a seek and is sent right away.
	partySeekThreshold = 3.0
	// partyPingInterval keeps the WebSocket alive through proxies and NATs.
	partyPingInterval = 30 * time.Second
)

// partyState is what the host is playing, as shared with viewers.
type partyState struct {
	Anime    string  `json:"anime,omitempty"`
	Episode  string  `json:"ep,omitempty"`
	AniID    int     `json:"aniId,omitempty"`
	TotalEps int     `json:"total,omitempty"`
	Cover    string  `json:"cover,omitempty"`
	Paused   bool    `json:"paused,omitempty"`
	Pos      float64 `json:"pos,omitempty"`
	Dur      float64 `json:"dur,omitempty"`
	Ready    bool    `json:"ready,omitempty"`
}

// active reports whether the host is actually playing something.
func (s partyState) active() bool { return s.Ready && strings.TrimSpace(s.Anime) != "" }

// partySync is sent when the host passes 80% of an episode.
type partySync struct {
	AniID    int `json:"aniId"`
	Episode  int `json:"episode"`
	TotalEps int `json:"totalEps"`
}

// partyPublisher decides when the host's state is worth sending: on changes
// (episode, pause/play, seeks) plus a heartbeat while playing, instead of a
// constant stream.
type partyPublisher struct {
	sent   bool
	last   partyState
	lastAt time.Time
}

func (p *partyPublisher) shouldSend(s partyState, now time.Time) bool {
	if !p.sent {
		return true
	}
	l := p.last
	if l.Anime != s.Anime || l.Episode != s.Episode || l.AniID != s.AniID || l.TotalEps != s.TotalEps ||
		l.Cover != s.Cover || l.Paused != s.Paused || l.Ready != s.Ready {
		return true
	}
	if !s.Ready {
		return false // idle: nothing to keep fresh
	}
	if math.Abs(s.Dur-l.Dur) > 1 {
		return true
	}
	expected := l.Pos
	if !l.Paused {
		expected += now.Sub(p.lastAt).Seconds()
	}
	if math.Abs(s.Pos-expected) > partySeekThreshold {
		return true // a seek
	}
	return !s.Paused && now.Sub(p.lastAt) >= partyHeartbeat
}

func (p *partyPublisher) markSent(s partyState, now time.Time) {
	p.sent, p.last, p.lastAt = true, s, now
}

func (p *partyPublisher) reset() { *p = partyPublisher{} }

// ---------------------------------------------------------------------------
// Room codes and links
// ---------------------------------------------------------------------------

// Room codes look like "TIDE-4821", using characters that can't be confused
// with each other. Must match the relay.
const partyCodeAlphabet = "ABCDEFGHJKMNPQRSTUVWXYZ23456789"

// normalizePartyCode accepts a code typed in any case, with or without the
// dash, or pasted as an invite link / koushin:// link, and returns it as
// "XXXX-XXXX".
func normalizePartyCode(raw string) (string, bool) {
	s := strings.TrimSpace(raw)
	if i := strings.IndexAny(s, "?#"); i >= 0 {
		s = s[:i]
	}
	s = strings.TrimRight(s, "/")
	if i := strings.LastIndex(s, "/"); i >= 0 {
		s = s[i+1:]
	}
	var b strings.Builder
	for _, r := range strings.ToUpper(s) {
		switch {
		case r == '-' || r == ' ':
			continue
		case strings.ContainsRune(partyCodeAlphabet, r):
			b.WriteRune(r)
		default:
			return "", false
		}
	}
	c := b.String()
	if len(c) != 8 {
		return "", false
	}
	return c[:4] + "-" + c[4:], true
}

func partyInviteURL(relay, code string) string {
	return strings.TrimRight(relay, "/") + "/join/" + code
}

// ---------------------------------------------------------------------------
// Relay HTTP API
// ---------------------------------------------------------------------------

// errPartyEnded means the room is gone and reconnecting won't help.
type errPartyEnded struct{ reason string }

func (e errPartyEnded) Error() string { return e.reason }

func isPartyEnded(err error) bool {
	var e errPartyEnded
	return errors.As(err, &e)
}

// relayError reads the relay's {"error": "..."} body into an error.
func relayError(resp *http.Response) error {
	var body struct {
		Error string `json:"error"`
	}
	b, _ := io.ReadAll(io.LimitReader(resp.Body, 2048))
	_ = json.Unmarshal(b, &body)
	msg := strings.TrimSpace(body.Error)
	if msg == "" {
		msg = fmt.Sprintf("relay returned HTTP %d", resp.StatusCode)
	}
	switch resp.StatusCode {
	case http.StatusNotFound, http.StatusForbidden:
		return errPartyEnded{reason: msg}
	}
	return errors.New(msg)
}

// createPartyRoom asks the relay for a new room.
func createPartyRoom(ctx context.Context, relay, ua string) (code, hostToken string, err error) {
	req, err := http.NewRequestWithContext(ctx, "POST", strings.TrimRight(relay, "/")+"/api/rooms", nil)
	if err != nil {
		return "", "", err
	}
	if ua != "" {
		req.Header.Set("User-Agent", ua)
	}
	resp, err := httpClient.Do(req)
	if err != nil {
		return "", "", fmt.Errorf("couldn't reach the watch party server: %w", err)
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusCreated {
		return "", "", relayError(resp)
	}
	var out struct {
		Code      string `json:"code"`
		HostToken string `json:"hostToken"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&out); err != nil {
		return "", "", err
	}
	if _, ok := normalizePartyCode(out.Code); !ok || out.HostToken == "" {
		return "", "", errors.New("the watch party server sent an invalid room")
	}
	return out.Code, out.HostToken, nil
}

// ---------------------------------------------------------------------------
// WebSocket connection with automatic reconnects
// ---------------------------------------------------------------------------

type partyRole string

const (
	partyRoleHost   partyRole = "host"
	partyRoleViewer partyRole = "viewer"
)

// partyHandlers receive events from the relay. They run on the connection's
// goroutine and must not block for long. Any of them may be nil.
type partyHandlers struct {
	OnState     func(partyState) // viewer: the host's latest state
	OnSync      func(partySync)  // viewer: host passed 80% of an episode
	OnHost      func(online bool)
	OnCount     func(viewers int) // host: number of viewers
	OnConnected func(connected bool)
	OnEnded     func(reason string) // the party is over; the connection has stopped
	OnPeople    func([]partyPerson) // AniList accounts shared by people in the room (you included)
}

// partyPerson is the AniList account a participant chose to share. It's used
// only for statistics (who you watch with).
type partyPerson struct {
	ID   int    `json:"id"`
	Name string `json:"name"`
	Host bool   `json:"host,omitempty"`
}

type partyMsg struct {
	T          string          `json:"t"`
	D          json.RawMessage `json:"d"`
	Viewers    int             `json:"viewers"`
	Online     bool            `json:"online"`
	HostOnline bool            `json:"hostOnline"`
	State      json.RawMessage `json:"state"`
}

type partyConn struct {
	relay, code, token, ua string
	role                   partyRole
	h                      partyHandlers
	me                     []byte // our "me" message, re-sent on every connection (nil: not sharing)

	out    chan []byte
	cancel context.CancelFunc
	done   chan struct{}

	mu        sync.Mutex
	ws        *websocket.Conn
	lastState []byte // host: re-sent after a reconnect
}

// dialParty connects to a room. The first connection attempt happens before
// it returns, so a wrong code or a full room is reported straight away;
// after that, dropped connections are retried in the background.
// me is the AniList account to share with the room, or nil.
func dialParty(parent context.Context, relay, code string, role partyRole, token, ua string, me *partyPerson, h partyHandlers) (*partyConn, error) {
	ctx, cancel := context.WithCancel(parent)
	c := &partyConn{
		relay: relay, code: code, token: token, ua: ua, role: role, h: h,
		out:    make(chan []byte, 32),
		cancel: cancel,
		done:   make(chan struct{}),
	}
	if me != nil {
		c.me, _ = json.Marshal(map[string]any{"t": "me", "d": partyPerson{ID: me.ID, Name: me.Name}})
	}
	dctx, dcancel := context.WithTimeout(ctx, 15*time.Second)
	ws, err := c.connect(dctx)
	dcancel()
	if err != nil {
		cancel()
		return nil, err
	}
	go c.run(ctx, ws)
	return c, nil
}

func (c *partyConn) wsURL() (string, error) {
	u, err := url.Parse(strings.TrimRight(c.relay, "/"))
	if err != nil {
		return "", err
	}
	switch u.Scheme {
	case "https":
		u.Scheme = "wss"
	case "http":
		u.Scheme = "ws"
	}
	u.Path += "/api/rooms/" + url.PathEscape(c.code) + "/ws"
	u.RawQuery = "role=" + string(c.role)
	return u.String(), nil
}

func (c *partyConn) connect(ctx context.Context) (*websocket.Conn, error) {
	target, err := c.wsURL()
	if err != nil {
		return nil, err
	}
	hdr := http.Header{}
	if c.ua != "" {
		hdr.Set("User-Agent", c.ua)
	}
	if c.role == partyRoleHost {
		hdr.Set("Authorization", "Bearer "+c.token)
	}
	ws, resp, err := websocket.Dial(ctx, target, &websocket.DialOptions{HTTPHeader: hdr})
	if err != nil {
		if resp != nil && resp.StatusCode != http.StatusSwitchingProtocols {
			if resp.Body != nil {
				defer resp.Body.Close()
			}
			return nil, relayError(resp)
		}
		return nil, fmt.Errorf("couldn't reach the watch party server: %w", err)
	}
	ws.SetReadLimit(64 << 10)
	c.mu.Lock()
	c.ws = ws
	c.mu.Unlock()
	return ws, nil
}

func (c *partyConn) run(ctx context.Context, ws *websocket.Conn) {
	defer close(c.done)
	backoff := []time.Duration{time.Second, 2 * time.Second, 5 * time.Second, 10 * time.Second, 20 * time.Second, 30 * time.Second}
	attempt := 0
	for {
		if c.h.OnConnected != nil {
			c.h.OnConnected(true)
		}
		err := c.session(ctx, ws)
		if ctx.Err() != nil {
			return
		}
		for {
			if isPartyEnded(err) {
				if c.h.OnEnded != nil {
					c.h.OnEnded(err.Error())
				}
				return
			}
			if c.h.OnConnected != nil {
				c.h.OnConnected(false)
			}
			logAppend("party: connection lost, retrying: ", err.Error())
			sleepCtx(ctx, backoff[min(attempt, len(backoff)-1)])
			attempt++
			if ctx.Err() != nil {
				return
			}
			dctx, dcancel := context.WithTimeout(ctx, 15*time.Second)
			ws, err = c.connect(dctx)
			dcancel()
			if err == nil {
				attempt = 0
				break
			}
		}
	}
}

// session runs one WebSocket connection until it drops.
func (c *partyConn) session(ctx context.Context, ws *websocket.Conn) error {
	sctx, cancel := context.WithCancel(ctx)
	defer cancel()
	defer ws.CloseNow()

	// Say who we are (if sharing), on every connection: the relay forgets
	// it when a connection drops.
	if c.me != nil {
		_ = ws.Write(sctx, websocket.MessageText, c.me)
	}

	// After a reconnect, give viewers the host's current state again.
	if c.role == partyRoleHost {
		c.mu.Lock()
		last := c.lastState
		c.mu.Unlock()
		if last != nil {
			_ = ws.Write(sctx, websocket.MessageText, last)
		}
	}

	writeErr := make(chan error, 1)
	go func() {
		t := time.NewTicker(partyPingInterval)
		defer t.Stop()
		for {
			var data []byte
			select {
			case <-sctx.Done():
				return
			case data = <-c.out:
			case <-t.C:
				data = []byte("ping")
			}
			wctx, wcancel := context.WithTimeout(sctx, 10*time.Second)
			err := ws.Write(wctx, websocket.MessageText, data)
			wcancel()
			if err != nil {
				writeErr <- err
				cancel()
				return
			}
		}
	}()

	for {
		_, data, err := ws.Read(sctx)
		if err != nil {
			switch websocket.CloseStatus(err) {
			case 4001:
				return errPartyEnded{reason: "The host ended the watch party."}
			case 4000:
				return errPartyEnded{reason: "This watch party is now being hosted from another Koushin."}
			}
			select {
			case werr := <-writeErr:
				return werr
			default:
			}
			return err
		}
		if string(data) == "pong" {
			continue
		}
		var m partyMsg
		if json.Unmarshal(data, &m) != nil {
			continue
		}
		switch m.T {
		case "hello":
			if c.role == partyRoleViewer {
				if c.h.OnHost != nil {
					c.h.OnHost(m.HostOnline)
				}
				if c.h.OnState != nil {
					var st partyState
					if len(m.State) > 0 && string(m.State) != "null" && json.Unmarshal(m.State, &st) == nil {
						c.h.OnState(st)
					} else {
						c.h.OnState(partyState{})
					}
				}
			} else if c.h.OnCount != nil {
				c.h.OnCount(m.Viewers)
			}
		case "state":
			var st partyState
			if c.h.OnState != nil && json.Unmarshal(m.D, &st) == nil {
				c.h.OnState(st)
			}
		case "sync":
			var s partySync
			if c.h.OnSync != nil && json.Unmarshal(m.D, &s) == nil {
				c.h.OnSync(s)
			}
		case "count":
			if c.h.OnCount != nil {
				c.h.OnCount(m.Viewers)
			}
		case "host":
			if c.h.OnHost != nil {
				c.h.OnHost(m.Online)
			}
		case "people":
			var people []partyPerson
			if c.h.OnPeople != nil && json.Unmarshal(m.D, &people) == nil {
				c.h.OnPeople(people)
			}
		case "ended":
			return errPartyEnded{reason: "The host ended the watch party."}
		}
	}
}

// send queues a message for the relay. State messages are remembered so they
// can be re-sent after a reconnect. If the queue is full (offline for a
// while), the message is dropped; the next state update catches viewers up.
func (c *partyConn) send(t string, d any) {
	b, err := json.Marshal(map[string]any{"t": t, "d": d})
	if err != nil {
		return
	}
	if t == "state" {
		c.mu.Lock()
		c.lastState = b
		c.mu.Unlock()
	}
	select {
	case c.out <- b:
	default:
	}
}

// close disconnects. If end is true (host only), the room is closed for
// everyone first.
func (c *partyConn) close(end bool) {
	c.mu.Lock()
	ws := c.ws
	c.mu.Unlock()
	if end && ws != nil {
		ctx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		_ = ws.Write(ctx, websocket.MessageText, []byte(`{"t":"end"}`))
		cancel()
	}
	c.cancel()
	if ws != nil {
		_ = ws.Close(websocket.StatusNormalClosure, "bye")
	}
	select {
	case <-c.done:
	case <-time.After(3 * time.Second):
	}
}
