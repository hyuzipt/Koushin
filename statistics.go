package main

// statistics.go connects Koushin to its local statistics (internal/stats).
//
// Everything is recorded automatically in the background, stored encrypted in
// %AppData%\Koushin\.state, and never sent anywhere. Recording never blocks:
// if statistics are off (no key in this build, or the files can't be opened),
// every helper here does nothing.

import (
	"errors"
	"fmt"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	"koushin/internal/stats"
)

// statsDB is nil when statistics are off.
var statsDB *stats.Store

// statsLiveEvery is how often the in-progress session is checkpointed for
// crash recovery.
const statsLiveEvery = 30 * time.Second

func statsDir() string { return filepath.Join(appDataDir(), ".state") }

// initStats opens the statistics store and records this launch.
func initStats(firstRun, autostart bool) {
	stats.Logf = func(format string, args ...any) { logAppend(fmt.Sprintf(format, args...)) }
	codec, err := stats.ProductionCodec()
	if err != nil {
		if errors.Is(err, stats.ErrNoKey) {
			logAppend("stats: off (this build has no statistics key)")
		} else {
			logAppend("stats: off: ", err.Error())
		}
		return
	}
	s, err := stats.Open(statsDir(), codec, stats.Options{})
	if err != nil {
		logAppend("stats: off: ", err.Error())
		return
	}
	statsDB = s
	logAppend("stats: on (", statsDir(), ")")
	statsRecord(stats.Event{Kind: stats.KindAppStart, App: &stats.AppInfo{
		Version: appVersion, Autostart: autostart, FirstRun: firstRun,
	}})
}

// closeStats records the clean shutdown and writes everything to disk.
func closeStats() { statsDB.Close() }

func statsRecord(e stats.Event) { statsDB.Record(e) }

func statsSetting(key string, on bool) {
	statsRecord(stats.Event{Kind: stats.KindSetting, Setting: &stats.SettingInfo{Key: key, Value: on}})
}

func statsFeature(name string) { statsRecord(stats.Event{Kind: stats.KindFeature, Feature: name}) }

func statsAniList(kind string, info stats.AniListInfo) {
	statsRecord(stats.Event{Kind: kind, AniList: &info})
}

func statsUpdate(kind string, info stats.UpdateInfo) {
	statsRecord(stats.Event{Kind: kind, Update: &info})
}

// statsParty records a watch party event.
func statsParty(kind string, info stats.PartyInfo) {
	statsRecord(stats.Event{Kind: kind, Party: &info})
}

// finishWatch records a finished playback session.
func finishWatch(w *stats.WatchSession) {
	if w == nil {
		return
	}
	if w.Filler == nil && w.AniID > 0 {
		if n, err := strconv.Atoi(strings.TrimSpace(w.Episode)); err == nil {
			w.Filler = fillerKnown(w.AniID, n)
		}
	}
	withCompanions(w)
	statsRecord(stats.Event{Kind: stats.KindWatch, T: w.End, Watch: w})
}

// errorClass shortens an error to a stable category for statistics.
func errorClass(err error) string {
	switch {
	case err == nil:
		return ""
	case errors.Is(err, errAniListRateLimited):
		return "rate-limited"
	}
	msg := err.Error()
	for _, c := range []string{"timeout", "deadline", "connection refused", "no such host", "http 4", "http 5", "no match", "no acceptable match"} {
		if strings.Contains(strings.ToLower(msg), c) {
			return c
		}
	}
	if len(msg) > 60 {
		msg = msg[:60]
	}
	return msg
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
func viewerKey(st partyState, code string) string {
	return fmt.Sprintf("party:%s:%d:%s:%s", code, st.AniID, st.Anime, st.Episode)
}

// statsViewerObserve feeds the host's state into the viewer's statistics.
func statsViewerObserve(st partyState, pos float64, code string) {
	if statsDB == nil {
		return
	}
	now := time.Now()
	if !st.active() {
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
	viewerTracker.SetContext("viewer", discordRPCEnabled())
	if tkey, refs, ok := takeThemes(&viewerThemesSeen); ok && tkey == key {
		viewerTracker.SetThemes(key, refs)
	}
	if now.Sub(viewerLiveAt) >= statsLiveEvery {
		viewerLiveAt = now
		statsDB.SetLiveWatch("party", viewerTracker.Live())
	}
}

// statsViewerEnd ends the viewer's mirrored session, if any.
func statsViewerEnd(reason string) {
	if !viewerTracker.Active() {
		return
	}
	finishWatch(viewerTracker.End(time.Now(), reason))
	viewerMetaKey = ""
	statsDB.SetLiveWatch("party", nil)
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
func statsPartyPeople(people []partyPerson, self int) {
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
