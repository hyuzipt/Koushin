package stats

import (
	"testing"
	"time"
)

func TestYearHabits(t *testing.T) {
	z := time.FixedZone("", 3600)
	at := func(d, h, m int) time.Time { return time.Date(2026, 12, d, h, m, 0, 0, z) }
	yes := true
	mod := func(e Event, f func(*WatchSession)) Event { f(e.Watch); return e }
	events := []Event{
		// Outside the window: none of it may count.
		mod(yearWatch(time.Date(2025, 5, 1, 3, 0, 0, 0, z), 1400, 9, "1", true), func(w *WatchSession) { w.ContentSec, w.Pauses, w.Filler = 9000, 50, &yes }),
		// 16 Dec: three episodes in one evening, the second at 2x, ending at 01:10 on the 17th.
		yearWatch(at(16, 22, 0), 1400, 1, "1", true),
		mod(yearWatch(at(16, 22, 25), 700, 1, "2", true), func(w *WatchSession) { w.ContentSec, w.SpeedMax = 1400, 4 }),
		mod(yearWatch(at(17, 0, 46), 1440, 1, "3", true), func(w *WatchSession) {
			w.Pauses, w.SeeksBack, w.SeekBackSec, w.SeeksFwd, w.SeekFwdSec = 2, 4, 40, 1, 90
			w.Played = [][2]float64{{0, 1440}}
			// Two presses in a row are one rewind; one more to the same scene
			// later, a tiny correction, and one back to the start.
			w.Seeks = [][3]float64{{610, 605, 100}, {605, 600, 101}, {620, 604, 200}, {700, 699, 300}, {800, 5, 400}, {100, 190, 500}}
			w.AudioLang, w.Resolution = "jpn", "1080p"
		}),
		// 18 Dec: a rewatch of episode 1, dubbed filler, in a party.
		mod(yearWatch(at(18, 20, 0), 1400, 1, "1", true), func(w *WatchSession) {
			w.Filler, w.AudioLang, w.Party = &yes, "eng", "host"
		}),
		// A glimpse says nothing.
		mod(yearWatch(at(19, 5, 0), 10, 1, "4", false), func(w *WatchSession) { w.Pauses = 9 }),
		{T: at(18, 21, 0).UnixMilli(), TZ: 60, Kind: KindPartyEnd, Party: &PartyInfo{Role: "host", Sec: 3000, PeakViewers: 3}},
		{T: at(18, 21, 0).UnixMilli(), TZ: 60, Kind: KindAniListSync, AniList: &AniListInfo{OK: true}},
		{T: at(18, 21, 0).UnixMilli(), TZ: 60, Kind: KindAniListSync, AniList: &AniListInfo{}},
		{T: at(28, 21, 0).UnixMilli(), TZ: 60, Kind: KindAniListSync, AniList: &AniListInfo{OK: true}}, // after the cutoff
	}
	ky := BuildKoushinYear(events, window2026)
	h := ky.Habits
	if h.LatestNight == nil || h.LatestNight.Local().Format("15:04") != "01:10" || h.LatestNight.Episode != "3" {
		t.Errorf("latest night: %+v", h.LatestNight)
	}
	if h.BiggestDay != "2026-12-16" || h.BiggestDayCount != 2 {
		t.Errorf("biggest day: %s %d", h.BiggestDay, h.BiggestDayCount)
	}
	if h.StreakDays != 3 || h.StreakFrom != "2026-12-16" {
		t.Errorf("streak: %d from %s", h.StreakDays, h.StreakFrom)
	}
	if h.SpedUp != 1 || h.SavedSec != 700 || h.Fastest == nil || h.Fastest.Value != 2 || h.Fastest.Episode != "2" {
		t.Errorf("speed: %d saved %v fastest %+v", h.SpedUp, h.SavedSec, h.Fastest)
	}
	if h.Pauses != 2 || h.SeeksBack != 4 || h.SeekFwdSec != 90 {
		t.Errorf("pauses and seeks: %+v", h)
	}
	if len(h.Rewound) != 1 || h.Rewound[0].Count != 2 || h.Rewound[0].Value != 600 {
		t.Errorf("rewound: %+v", h.Rewound)
	}
	if len(h.Rewatched) != 1 || h.Rewatched[0].Episode != "1" || h.Rewatched[0].Count != 2 {
		t.Errorf("rewatched: %+v", h.Rewatched)
	}
	if h.Filler != 1 || len(h.FillerShows) != 1 {
		t.Errorf("filler: %d %+v", h.Filler, h.FillerShows)
	}
	if h.AudioJaSec != 1440 || h.AudioOther != 1400 || len(h.Resolutions) != 1 {
		t.Errorf("audio: %+v", h)
	}
	if h.Hosted != 1 || h.Joined != 0 || h.PartyPeak != 3 || len(h.PartyShows) != 1 || h.Syncs != 1 {
		t.Errorf("party and app: %+v", h)
	}
	if time.UnixMilli(h.DetailSince).In(z).Day() != 17 {
		t.Errorf("detail since: %v", h.DetailSince)
	}
}

func TestYearHabitsEmpty(t *testing.T) {
	h := BuildKoushinYear(nil, window2026).Habits
	if h.LatestNight != nil || h.Fastest != nil || h.StreakDays != 0 || h.BiggestDay != "" || h.Rewound != nil {
		t.Errorf("empty year: %+v", h)
	}
}

func TestLongestStreak(t *testing.T) {
	n, from := longestStreak(map[string]float64{"2026-02-27": 100, "2026-02-28": 100, "2026-03-01": 100, "2026-03-02": 30, "2026-03-03": 100})
	if n != 3 || from != "2026-02-27" {
		t.Errorf("got %d from %s", n, from)
	}
}
