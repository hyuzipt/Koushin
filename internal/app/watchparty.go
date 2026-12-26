package app

// watchparty.go is the watch party feature: the tray menu, the join page,
// mirroring the host's presence for viewers, and AniList sync for viewers.
// The relay protocol is in internal/relay; the relay itself is in relay/.
//
// How it works: the host plays anime in mpv (and usually screenshares on
// Discord). Their Koushin sends what's playing to the relay. Viewers'
// Koushin shows the same normal Discord status as if they were watching it
// themselves, and can update their own AniList when the host finishes an
// episode.

import (
	"context"
	"crypto/subtle"
	"encoding/json"
	"fmt"
	"math"
	"net"
	"net/http"
	"net/url"
	"strings"
	"sync"
	"time"

	"github.com/getlantern/systray"

	"koushin/internal/anilist"
	"koushin/internal/config"
	"koushin/internal/discord"
	"koushin/internal/record"
	"koushin/internal/relay"
	"koushin/internal/stats"
	"koushin/internal/util"
	"koushin/internal/winapi"
	"koushin/web"
)

type partyMode int

const (
	partyModeOff partyMode = iota
	partyModeHosting
	partyModeViewing
)

// party is the current watch party, if any. gen changes every time a party
// starts or stops, so events from an old connection are ignored.
var party struct {
	mu        sync.Mutex
	gen       int
	mode      partyMode
	code      string
	relay     string
	conn      *relay.Conn
	connected bool

	// statistics
	startedAt  time.Time
	peak       int
	reconnects int
	dropped    bool // the connection dropped and hasn't come back yet

	// host
	pub     relay.Publisher
	viewers int

	// viewer
	state       relay.State
	stateAt     time.Time
	hostOnline  bool
	rewatch     bool
	rewatchFor  int
	syncAniList bool
	synced      map[string]bool
}

var (
	menuParty       *systray.MenuItem
	menuPartyHost   *systray.MenuItem
	menuPartyJoin   *systray.MenuItem
	menuPartyStatus *systray.MenuItem
	menuPartyInvite *systray.MenuItem
	menuPartySync   *systray.MenuItem
	menuPartyLeave  *systray.MenuItem
)

var errRelayNotConfigured error = userError("Watch parties aren't set up in this build of Koushin yet (no relay server address).")

// relayURL returns the watch party relay address, or an error if this build
// doesn't have one.
func relayURL() (string, error) {
	u := strings.TrimRight(strings.TrimSpace(config.Load().RelayURL), "/")
	if u == "" || strings.Contains(u, "YOUR-SUBDOMAIN") {
		return "", errRelayNotConfigured
	}
	return u, nil
}

// ---------------------------------------------------------------------------
// Hooks used by the playback loop (main.go)
// ---------------------------------------------------------------------------

// partyViewing reports whether this Koushin is a viewer in a watch party. While
// it is, local mpv playback is ignored and the host's state is shown instead.
func partyViewing() bool {
	party.mu.Lock()
	defer party.mu.Unlock()
	return party.mode == partyModeViewing
}

// partyPublish sends the host's playback state to the room when it changed
// meaningfully (see relay.Publisher). It is called on every playback tick.
func partyPublish(p playbackSnapshot) {
	party.mu.Lock()
	defer party.mu.Unlock()
	if party.mode != partyModeHosting || party.conn == nil {
		return
	}
	var s relay.State
	if p.Ready && p.Anime != "" {
		s = relay.State{
			Anime:    p.Anime,
			Episode:  p.Episode,
			AniID:    p.AniID,
			TotalEps: p.TotalEps,
			Cover:    p.CoverURL,
			Paused:   p.Paused,
			Pos:      math.Round(p.Pos*10) / 10,
			Dur:      math.Round(p.Dur*10) / 10,
			Ready:    true,
		}
	}
	now := time.Now()
	if party.pub.ShouldSend(s, now) {
		party.pub.MarkSent(s, now)
		party.conn.Send("state", s)
	}
}

// partyPublishIdle tells viewers the host stopped playing.
func partyPublishIdle() { partyPublish(playbackSnapshot{}) }

// partyPublishSync tells viewers the host passed 80% of an episode.
func partyPublishSync(aniID, episode, totalEps int) {
	party.mu.Lock()
	defer party.mu.Unlock()
	if party.mode == partyModeHosting && party.conn != nil && aniID > 0 && episode > 0 {
		party.conn.Send("sync", relay.Sync{AniID: aniID, Episode: episode, TotalEps: totalEps})
	}
}

// partyApplyViewerPresence shows the host's anime as this viewer's normal
// Discord status (and tray tooltip).
// viewerThemesFor is the host's episode whose OP/ED the viewer's tray shows.
// Only used from the playback loop goroutine.
var viewerThemesFor string

// viewerThemesShowing looks up the OP/ED when the host's episode changes
// (key "" = nothing playing).
func viewerThemesShowing(ctx context.Context, key string, st relay.State) {
	if key == viewerThemesFor {
		return
	}
	viewerThemesFor = key
	trayThemesFor(key)
	if key != "" && st.AniID > 0 {
		go lookupThemes(ctx, key, st.AniID, st.Episode, st.TotalEps)
	}
}

func partyApplyViewerPresence(ctx context.Context, cfg config.Config, mgr *discord.Manager) {
	party.mu.Lock()
	st, at, online, rewatch, code := party.state, party.stateAt, party.hostOnline, party.rewatch, party.code
	party.mu.Unlock()

	if !online || !st.Active() {
		statsViewerEnd("party-idle")
		discord.ApplyActivity(cfg.DiscordAppID, mgr, nil)
		traySetIdle()
		viewerThemesShowing(ctx, "", st)
		return
	}
	viewerThemesShowing(ctx, viewerKey(st, code), st)

	pos := st.Pos
	if !st.Paused && st.Dur > 0 && !at.IsZero() {
		pos = min(pos+time.Since(at).Seconds(), st.Dur)
	}
	statsViewerObserve(st, pos, code)
	episodeLabel := ""
	if ep := strings.TrimSpace(st.Episode); ep != "" {
		if st.TotalEps > 0 {
			episodeLabel = fmt.Sprintf("%s/%d", ep, st.TotalEps)
		} else {
			episodeLabel = ep + "/??"
		}
	}
	act := discord.BuildActivity(st.Anime, episodeLabel, st.Cover, cfg.SmallImage, anilist.URL(st.AniID), pos, st.Dur, st.Paused, rewatch)
	discord.ApplyActivity(cfg.DiscordAppID, mgr, act)

	percent := -1
	if st.Dur > 0 {
		percent = min(max(int(pos/st.Dur*100+0.5), 0), 100)
	}
	traySetWatching(st.Anime, st.Episode, percent, st.TotalEps)
}

// ---------------------------------------------------------------------------
// Starting, joining and leaving
// ---------------------------------------------------------------------------

// partyMe is the AniList account to share with the room, if the user is
// signed in and hasn't turned sharing off on the join page.
func partyMe() *relay.Person {
	config.Store.Mu.RLock()
	defer config.Store.Mu.RUnlock()
	if !config.Store.PartyShareAniList || config.Store.AccessToken == "" || config.Store.UserID <= 0 || strings.TrimSpace(config.Store.Username) == "" {
		return nil
	}
	return &relay.Person{ID: config.Store.UserID, Name: config.Store.Username}
}

// partyPeopleHandler records who's in the room (for statistics).
func partyPeopleHandler(gen int) func([]relay.Person) {
	return func(people []relay.Person) {
		config.Store.Mu.RLock()
		self := config.Store.UserID
		config.Store.Mu.RUnlock()
		partyUpdate(gen, func() { statsPartyPeople(people, self) })
	}
}

// startHosting creates a room, connects as its host and copies the invite link.
func startHosting(ctx context.Context) {
	addr, err := relayURL()
	if err != nil {
		winapi.MessageBox("Koushin: Watch party", err.Error(), winapi.MBOK|winapi.MBIconError)
		return
	}
	party.mu.Lock()
	if party.mode != partyModeOff {
		party.mu.Unlock()
		return
	}
	party.gen++
	gen := party.gen
	party.mu.Unlock()

	setEnabled(menuPartyHost, false)
	defer refreshPartyMenu()

	ua := config.Load().UserAgent
	cctx, cancel := context.WithTimeout(ctx, 15*time.Second)
	code, token, err := relay.CreateRoom(cctx, addr, ua)
	cancel()
	if err != nil {
		util.Log("party: create room failed: ", err.Error())
		record.Party(stats.KindPartyFail, stats.PartyInfo{Role: "host", Reason: record.ErrorClass(err)})
		winapi.MessageBox("Koushin: Watch party", "Couldn't start a watch party:\n\n"+err.Error(), winapi.MBOK|winapi.MBIconError)
		return
	}

	conn, err := relay.Dial(ctx, addr, code, relay.RoleHost, token, ua, partyMe(), relay.Handlers{
		OnPeople: partyPeopleHandler(gen),
		OnCount: func(n int) {
			if partyUpdate(gen, func() { party.viewers = n; party.peak = max(party.peak, n) }) {
				refreshPartyMenu()
			}
		},
		OnConnected: func(c bool) {
			if partyUpdate(gen, func() {
				partyNoteConnectedLocked(c)
				party.connected = c
				if c {
					party.pub.Reset() // the relay gets a fresh state after reconnecting
				}
			}) {
				refreshPartyMenu()
			}
		},
		OnEnded: func(reason string) { partyEnded(gen, reason) },
	})
	if err != nil {
		util.Log("party: host connect failed: ", err.Error())
		record.Party(stats.KindPartyFail, stats.PartyInfo{Role: "host", Reason: record.ErrorClass(err)})
		winapi.MessageBox("Koushin: Watch party", "Couldn't start a watch party:\n\n"+err.Error(), winapi.MBOK|winapi.MBIconError)
		return
	}

	party.mu.Lock()
	if party.gen != gen {
		party.mu.Unlock()
		conn.Close(true)
		return
	}
	party.mode, party.code, party.relay, party.conn = partyModeHosting, code, addr, conn
	party.startedAt = time.Now()
	party.connected = true
	party.pub.Reset()
	party.mu.Unlock()
	refreshPartyMenu()
	util.Log("party: hosting ", code)
	record.Party(stats.KindPartyStart, stats.PartyInfo{Role: "host", Code: code})

	link := relay.InviteURL(addr, code)
	clip := "Invite link (copied to your clipboard):"
	if err := winapi.CopyToClipboard(link); err != nil {
		clip = "Invite link:"
	}
	go winapi.MessageBox("Koushin: Watch party",
		"Your watch party is live!\n\n"+clip+"\n"+link+"\n\nRoom code: "+code+
			"\n\nFriends can open the link, or choose Watch party → Join a watch party… in Koushin's tray menu.",
		winapi.MBOK|winapi.MBIconInfo)
}

// joinParty connects to a room as a viewer. It returns once the first
// connection succeeded (or failed), so the join page can show the result.
func joinParty(ctx context.Context, code string, syncAniList, shareAniList bool) error {
	addr, err := relayURL()
	if err != nil {
		return err
	}
	code, ok := relay.NormalizeCode(code)
	if !ok {
		return userError("That doesn't look like a room code. Codes look like ABCD-2345.")
	}

	party.mu.Lock()
	switch {
	case party.mode == partyModeHosting:
		party.mu.Unlock()
		return userError("You're hosting a watch party right now. End it from the tray menu first.")
	case party.mode == partyModeViewing && party.code == code:
		party.mu.Unlock()
		return nil // already in this room
	}
	party.mu.Unlock()
	leaveParty(false) // switching rooms

	// Remember the sharing choice first: it decides what we send on connect.
	config.Store.Mu.Lock()
	shareChanged := config.Store.PartyShareAniList != shareAniList
	config.Store.PartyShareAniList = shareAniList
	config.Store.Mu.Unlock()
	if shareChanged {
		config.Store.Save()
		record.Setting("party_share_anilist", shareAniList)
	}

	party.mu.Lock()
	party.gen++
	gen := party.gen
	party.syncAniList = syncAniList
	party.synced = map[string]bool{}
	party.mu.Unlock()

	conn, err := relay.Dial(ctx, addr, code, relay.RoleViewer, "", config.Load().UserAgent, partyMe(), relay.Handlers{
		OnPeople: partyPeopleHandler(gen),
		OnState:  func(s relay.State) { partyGotState(gen, s) },
		OnSync:   func(s relay.Sync) { partyGotSync(gen, s) },
		OnHost: func(online bool) {
			if partyUpdate(gen, func() { party.hostOnline = online }) {
				refreshPartyMenu()
			}
		},
		OnConnected: func(c bool) {
			if partyUpdate(gen, func() { partyNoteConnectedLocked(c); party.connected = c }) {
				refreshPartyMenu()
			}
		},
		OnEnded: func(reason string) { partyEnded(gen, reason) },
	})
	if err != nil {
		partyUpdate(gen, resetPartyLocked)
		util.Log("party: join failed: ", err.Error())
		record.Party(stats.KindPartyFail, stats.PartyInfo{Role: "viewer", Reason: record.ErrorClass(err)})
		return err
	}

	party.mu.Lock()
	if party.gen != gen {
		party.mu.Unlock()
		conn.Close(false)
		return userError("Join cancelled.")
	}
	party.mode, party.code, party.relay, party.conn = partyModeViewing, code, addr, conn
	party.startedAt = time.Now()
	party.connected = true
	party.mu.Unlock()

	config.Store.Mu.Lock()
	config.Store.PartySyncAniList = syncAniList
	config.Store.Mu.Unlock()
	config.Store.Save()

	refreshPartyMenu()
	util.Log("party: joined ", code)
	record.Party(stats.KindPartyStart, stats.PartyInfo{Role: "viewer", Code: code})
	return nil
}

// partyShutdown leaves or ends any watch party as Koushin quits.
func partyShutdown() {
	party.mu.Lock()
	hosting := party.mode == partyModeHosting
	party.mu.Unlock()
	leaveParty(hosting)
}

// leaveParty leaves (or, for the host, ends) the current watch party.
func leaveParty(end bool) {
	party.mu.Lock()
	conn := party.conn
	wasHost := party.mode == partyModeHosting
	reason := "left"
	if wasHost {
		reason = "ended"
	}
	partyRecordEndLocked(reason)
	party.gen++
	resetPartyLocked()
	party.mu.Unlock()
	if conn != nil {
		conn.Close(end && wasHost)
	}
	refreshPartyMenu()
}

// partyRecordEndLocked records the end of the current party for statistics.
func partyRecordEndLocked(reason string) {
	if party.mode == partyModeOff || party.startedAt.IsZero() {
		return
	}
	role := "host"
	if party.mode == partyModeViewing {
		role = "viewer"
	}
	start, now := party.startedAt.UnixMilli(), time.Now().UnixMilli()
	people := companionsDuring(start, now)
	statsPartyPeopleGone()
	record.Party(stats.KindPartyEnd, stats.PartyInfo{
		Role: role, Code: party.code, Start: start,
		Sec: time.Since(party.startedAt).Seconds(), PeakViewers: party.peak,
		Reconnects: party.reconnects, Reason: reason, People: people,
	})
}

// partyNoteConnectedLocked counts reconnections for statistics.
func partyNoteConnectedLocked(connected bool) {
	if !connected {
		party.dropped = true
	} else if party.dropped {
		party.dropped = false
		party.reconnects++
	}
}

func resetPartyLocked() {
	party.mode, party.code, party.relay, party.conn = partyModeOff, "", "", nil
	party.startedAt, party.peak, party.reconnects, party.dropped = time.Time{}, 0, 0, false
	party.connected, party.viewers = false, 0
	party.pub.Reset()
	party.state, party.stateAt, party.hostOnline = relay.State{}, time.Time{}, false
	party.rewatch, party.rewatchFor = false, 0
	party.syncAniList, party.synced = false, nil
}

// partyUpdate runs fn under the lock if gen is still the current party.
func partyUpdate(gen int, fn func()) bool {
	party.mu.Lock()
	defer party.mu.Unlock()
	if party.gen != gen {
		return false
	}
	fn()
	return true
}

func partyEnded(gen int, reason string) {
	party.mu.Lock()
	if party.gen != gen {
		party.mu.Unlock()
		return
	}
	partyRecordEndLocked("closed: " + reason)
	party.gen++
	resetPartyLocked()
	party.mu.Unlock()
	refreshPartyMenu()
	util.Log("party: ended: ", reason)
	go winapi.MessageBox("Koushin: Watch party", reason, winapi.MBOK|winapi.MBIconInfo)
}

func partyGotState(gen int, s relay.State) {
	var checkRewatch int
	ok := partyUpdate(gen, func() {
		party.state, party.stateAt = s, time.Now()
		if s.AniID != party.rewatchFor {
			party.rewatchFor, party.rewatch = s.AniID, false
			checkRewatch = s.AniID
		}
	})
	// "Rewatching" depends on the viewer's own AniList, so look it up here.
	if ok && checkRewatch > 0 {
		go func() {
			r := anilist.IsRewatching(context.Background(), checkRewatch)
			partyUpdate(gen, func() {
				if party.rewatchFor == checkRewatch {
					party.rewatch = r
				}
			})
		}()
	}
}

func partyGotSync(gen int, s relay.Sync) {
	var run bool
	partyUpdate(gen, func() {
		k := fmt.Sprintf("%d:%d", s.AniID, s.Episode)
		if party.syncAniList && s.AniID > 0 && s.Episode > 0 && !party.synced[k] {
			party.synced[k] = true
			run = true
		}
	})
	if !run {
		return
	}
	config.Store.Mu.RLock()
	tok, uid := config.Store.AccessToken, config.Store.UserID
	config.Store.Mu.RUnlock()
	if strings.TrimSpace(tok) == "" || uid <= 0 {
		return
	}
	go func() {
		c, cancel := context.WithTimeout(context.Background(), 15*time.Second)
		defer cancel()
		res, err := anilist.SyncProgress(c, tok, uid, s.AniID, s.Episode, s.TotalEps)
		if err != nil {
			util.Log("party: AniList sync error: ", err.Error())
		}
		record.AniList(stats.KindAniListSync, res.StatsInfo(uid, s.AniID, s.Episode, s.TotalEps, "party", err))
	}()
}

// ---------------------------------------------------------------------------
// Tray menu
// ---------------------------------------------------------------------------

func addPartyMenu(ctx context.Context) {
	menuParty = systray.AddMenuItem("Watch party", "Watch anime together with friends")
	menuPartyHost = menuParty.AddSubMenuItem("Host a watch party", "Start a room and copy an invite link")
	menuPartyJoin = menuParty.AddSubMenuItem("Join a watch party…", "Join a friend's room with a code or invite link")
	menuPartyStatus = menuParty.AddSubMenuItem("Watch party", "")
	menuPartyStatus.Disable()
	menuPartyInvite = menuParty.AddSubMenuItem("Copy invite link", "Copy this room's invite link to the clipboard")
	menuPartySync = menuParty.AddSubMenuItemCheckbox("Update my AniList", "Update your AniList when the host finishes an episode", false)
	menuPartyLeave = menuParty.AddSubMenuItem("Leave watch party", "")
	systray.AddSeparator()
	refreshPartyMenu()

	go func() {
		for {
			select {
			case <-menuPartyHost.ClickedCh:
				go startHosting(ctx)

			case <-menuPartyJoin.ClickedCh:
				record.Feature("join-page")
				openJoinPage(ctx, "")

			case <-menuPartyInvite.ClickedCh:
				party.mu.Lock()
				code, addr := party.code, party.relay
				party.mu.Unlock()
				if code == "" {
					continue
				}
				link := relay.InviteURL(addr, code)
				record.Feature("copy-invite")
				if err := winapi.CopyToClipboard(link); err != nil {
					go winapi.MessageBox("Koushin: Watch party", "Invite link:\n"+link, winapi.MBOK|winapi.MBIconInfo)
				}

			case <-menuPartySync.ClickedCh:
				config.Store.Mu.RLock()
				signedIn := config.Store.AccessToken != ""
				config.Store.Mu.RUnlock()
				var on bool
				party.mu.Lock()
				if party.mode == partyModeViewing && signedIn {
					party.syncAniList = !party.syncAniList
				}
				on = party.syncAniList
				party.mu.Unlock()
				if !signedIn {
					go winapi.MessageBox("Koushin: Watch party", "Sign in to AniList first (tray menu → Sign in to AniList…).", winapi.MBOK|winapi.MBIconInfo)
				} else {
					config.Store.Mu.Lock()
					config.Store.PartySyncAniList = on
					config.Store.Mu.Unlock()
					config.Store.Save()
					record.Setting("party_sync_anilist", on)
				}
				refreshPartyMenu()

			case <-menuPartyLeave.ClickedCh:
				party.mu.Lock()
				hosting := party.mode == partyModeHosting
				party.mu.Unlock()
				go leaveParty(hosting)

			case <-ctx.Done():
				party.mu.Lock()
				hosting := party.mode == partyModeHosting
				party.mu.Unlock()
				leaveParty(hosting)
				return
			}
		}
	}()
}

func showItem(item *systray.MenuItem, on bool) {
	if item == nil {
		return
	}
	if on {
		item.Show()
	} else {
		item.Hide()
	}
}

func refreshPartyMenu() {
	if menuParty == nil {
		return
	}
	party.mu.Lock()
	mode, code, connected := party.mode, party.code, party.connected
	viewers, hostOnline, syncOn := party.viewers, party.hostOnline, party.syncAniList
	party.mu.Unlock()

	// Note: changing a hidden item (title, check, enabled) makes the tray
	// library show it again, so only touch items that are visible.
	showItem(menuPartyHost, mode == partyModeOff)
	showItem(menuPartyJoin, mode == partyModeOff)
	if mode == partyModeOff {
		setEnabled(menuPartyHost, true)
	}
	showItem(menuPartyStatus, mode != partyModeOff)
	showItem(menuPartyInvite, mode != partyModeOff)
	showItem(menuPartySync, mode == partyModeViewing)
	showItem(menuPartyLeave, mode != partyModeOff)

	switch mode {
	case partyModeOff:
		menuParty.SetTitle("Watch party")
	case partyModeHosting:
		status := fmt.Sprintf("Hosting %s · %d viewer%s", code, viewers, plural(viewers))
		if !connected {
			status = "Hosting " + code + " · reconnecting…"
		}
		menuPartyStatus.SetTitle(status)
		menuParty.SetTitle("Watch party (hosting)")
		menuPartyLeave.SetTitle("End watch party")
		menuPartyLeave.SetTooltip("Close the room for everyone")
	case partyModeViewing:
		status := "In party " + code
		switch {
		case !connected:
			status += " · reconnecting…"
		case !hostOnline:
			status += " · host is away"
		}
		menuPartyStatus.SetTitle(status)
		menuParty.SetTitle("Watch party (joined)")
		setChecked(menuPartySync, syncOn)
		menuPartyLeave.SetTitle("Leave watch party")
		menuPartyLeave.SetTooltip("Stop following this watch party")
	}
}

// userError is an error whose message is shown to the user as-is.
type userError string

func (e userError) Error() string { return string(e) }

func plural(n int) string {
	if n == 1 {
		return ""
	}
	return "s"
}

// ---------------------------------------------------------------------------
// Invite links (koushin://join/CODE)
// ---------------------------------------------------------------------------

// handleDeepLink opens the join page for a koushin://join/CODE link (or a
// pasted invite link / code).
func handleDeepLink(ctx context.Context, raw string) {
	raw = strings.TrimSpace(raw)
	if raw == "" {
		return
	}
	if code, ok := relay.NormalizeCode(raw); ok {
		openJoinPage(ctx, code)
	}
}

// ---------------------------------------------------------------------------
// Join page
// ---------------------------------------------------------------------------

// openJoinPage serves a small local page where the user confirms the room
// code and chooses whether to update their AniList, then opens it.
func openJoinPage(ctx context.Context, code string) {
	ln, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		util.Log("party: join page: ", err.Error())
		return
	}
	token := util.RandBase64URL(18)
	authorized := func(r *http.Request) bool {
		return subtle.ConstantTimeCompare([]byte(r.Header.Get("X-Koushin-Token")), []byte(token)) == 1
	}
	done := make(chan struct{}, 1)

	mux := http.NewServeMux()
	mux.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		if r.URL.Path != "/" {
			http.NotFound(w, r)
			return
		}
		w.Header().Set("Content-Type", "text/html; charset=utf-8")
		w.Header().Set("Cache-Control", "no-store")
		_, _ = w.Write(web.Page("party.html"))
	})
	mux.HandleFunc("/api/context", func(w http.ResponseWriter, r *http.Request) {
		if !authorized(r) {
			util.WriteJSON(w, http.StatusForbidden, map[string]any{"error": "forbidden"})
			return
		}
		config.Store.Mu.RLock()
		signedIn, username, syncPref, sharePref := config.Store.AccessToken != "", config.Store.Username, config.Store.PartySyncAniList, config.Store.PartyShareAniList
		config.Store.Mu.RUnlock()
		party.mu.Lock()
		hosting := party.mode == partyModeHosting
		party.mu.Unlock()
		_, relayErr := relayURL()
		util.WriteJSON(w, http.StatusOK, map[string]any{
			"code":         code,
			"signedIn":     signedIn,
			"username":     username,
			"syncAniList":  signedIn && syncPref,
			"shareAniList": signedIn && sharePref,
			"hosting":      hosting,
			"configured":   relayErr == nil,
		})
	})
	mux.HandleFunc("/api/join", func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodPost || !authorized(r) {
			util.WriteJSON(w, http.StatusForbidden, map[string]any{"error": "forbidden"})
			return
		}
		var body struct {
			Code         string `json:"code"`
			SyncAniList  bool   `json:"syncAniList"`
			ShareAniList *bool  `json:"shareAniList"`
		}
		if json.NewDecoder(r.Body).Decode(&body) != nil {
			util.WriteJSON(w, http.StatusBadRequest, map[string]any{"error": "Invalid request."})
			return
		}
		config.Store.Mu.RLock()
		signedIn, share := config.Store.AccessToken != "", config.Store.PartyShareAniList
		config.Store.Mu.RUnlock()
		if signedIn && body.ShareAniList != nil {
			share = *body.ShareAniList // not signed in: the box is disabled, keep the saved choice
		}
		if err := joinParty(ctx, body.Code, body.SyncAniList && signedIn, share); err != nil {
			util.WriteJSON(w, http.StatusOK, map[string]any{"error": err.Error()})
			return
		}
		select {
		case done <- struct{}{}:
		default:
		}
		util.WriteJSON(w, http.StatusOK, map[string]any{"ok": true})
	})

	srv := &http.Server{Handler: mux, ReadHeaderTimeout: 5 * time.Second}
	go func() { _ = srv.Serve(ln) }()
	go func() {
		select {
		case <-done:
			time.Sleep(5 * time.Second)
		case <-time.After(10 * time.Minute):
		case <-ctx.Done():
		}
		c, cancel := context.WithTimeout(context.Background(), 2*time.Second)
		_ = srv.Shutdown(c)
		cancel()
	}()

	winapi.OpenBrowser("http://" + ln.Addr().String() + "/#t=" + url.QueryEscape(token))
}
