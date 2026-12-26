package app

// statistics.go records what was watched: finished sessions, watch party
// viewers and who they watched with. The recording itself is in
// internal/record.

import (
	"fmt"
	"strconv"
	"strings"
	"sync"
	"time"

	"koushin/internal/anime"
	"koushin/internal/discord"
	"koushin/internal/record"
	"koushin/internal/relay"
	"koushin/internal/stats"
)

// finishWatch records a finished playback session.
func finishWatch(w *stats.WatchSession) {
	if w == nil {
		return
	}
	if w.Filler == nil && w.AniID > 0 {
		if n, err := strconv.Atoi(strings.TrimSpace(w.Episode)); err == nil {
			w.Filler = anime.FillerKnown(w.AniID, n)
		}
	}
	withCompanions(w)
	record.Event(stats.Event{Kind: stats.KindWatch, T: w.End, Watch: w})
}

// currentPartyRole returns "host", "viewer" or "" for the current watch party.
func currentPartyRole() string {
	party.mu.Lock()
	defer party.mu.Unlock()
	switch party.mode {
	case partyModeHosting:
		return "host"
	case partyModeViewing:
		return "viewer"
	}
	return ""
}

// ---------------------------------------------------------------------------
// Watch party viewers: their "playback" is the host's, mirrored from the
// relay. Only touched from the playback loop goroutine.
// ---------------------------------------------------------------------------

var (
	viewerTracker    stats.Tracker
	viewerLiveAt     time.Time
	viewerMetaKey    string
	viewerThemesSeen int64
)

// viewerKey identifies what the host is playing, for a viewer.
func viewerKey(st relay.State, code string) string {
	return fmt.Sprintf("party:%s:%d:%s:%s", code, st.AniID, st.Anime, st.Episode)
}

// statsViewerObserve feeds the host's state into the viewer's statistics.
func statsViewerObserve(st relay.State, pos float64, code string) {
	if record.DB == nil {
		return
	}
	now := time.Now()
	if !st.Active() {
		statsViewerEnd("party-idle")
		return
	}
	key := viewerKey(st, code)
	finishWatch(viewerTracker.Observe(stats.Obs{Now: now, Key: key, Pos: pos, Dur: st.Dur, Speed: 1, Paused: st.Paused}))
	if viewerMetaKey != key {
		viewerMetaKey = key
		viewerTracker.SetMeta(key, stats.Meta{
			AniID: st.AniID, Title: st.Anime, Episode: st.Episode, TotalEps: st.TotalEps,
			Source: "party", Resolved: "host",
		})
	}
	viewerTracker.SetContext("viewer", discord.Enabled())
	if tkey, refs, ok := takeThemes(&viewerThemesSeen); ok && tkey == key {
		viewerTracker.SetThemes(key, refs)
	}
	if now.Sub(viewerLiveAt) >= record.LiveEvery {
		viewerLiveAt = now
		record.DB.SetLiveWatch("party", viewerTracker.Live())
	}
}

// statsViewerEnd ends the viewer's mirrored session, if any.
func statsViewerEnd(reason string) {
	if !viewerTracker.Active() {
		return
	}
	finishWatch(viewerTracker.End(time.Now(), reason))
	viewerMetaKey = ""
	record.DB.SetLiveWatch("party", nil)
}

// ---------------------------------------------------------------------------
// Watch party companions
// ---------------------------------------------------------------------------

// companions remembers when each person who shared their AniList account was
// in the room, so finished watch sessions and parties can say who they were
// with. It's only kept in memory, for a day.
var companions struct {
	mu sync.Mutex
	p  stats.Presence
}

// statsPartyPeople updates who's in the room from the relay's list (which
// includes us when we share our own account; self is skipped).
func statsPartyPeople(people []relay.Person, self int) {
	list := make([]stats.Companion, 0, len(people))
	for _, p := range people {
		if p.ID > 0 && p.ID != self {
			list = append(list, stats.Companion{ID: p.ID, Name: p.Name, Host: p.Host})
		}
	}
	companions.mu.Lock()
	companions.p.Update(list, time.Now())
	companions.mu.Unlock()
}

// statsPartyPeopleGone marks everyone as gone (we left, or the party ended).
func statsPartyPeopleGone() {
	companions.mu.Lock()
	companions.p.Update(nil, time.Now())
	companions.mu.Unlock()
}

func companionsDuring(from, to int64) []stats.Companion {
	companions.mu.Lock()
	defer companions.mu.Unlock()
	return companions.p.During(from, to, time.Now())
}

// withCompanions fills in who a finished watch session was watched with.
func withCompanions(w *stats.WatchSession) {
	if w.Party == "" {
		return
	}
	companions.mu.Lock()
	w.With = companions.p.ShareOf(w, time.Now())
	companions.mu.Unlock()
}
