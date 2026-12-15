package stats

import (
	"testing"
	"time"
)

var seqCounter uint64

func watchEvent(start time.Time, playSec float64, aniID int, ep string, completed bool) Event {
	end := start.Add(time.Duration(playSec * float64(time.Second)))
	w := &WatchSession{
		ID: newID(), Start: start.UnixMilli(), End: end.UnixMilli(),
		AniID: aniID, Title: "Show", Episode: ep, PlaySec: playSec, ContentSec: playSec,
		Duration: 1440, Completed: completed,
	}
	// Hour buckets, like the tracker produces.
	for t := start; t.Before(end); {
		h := t.UTC().Truncate(time.Hour)
		next := h.Add(time.Hour)
		if next.After(end) {
			next = end
		}
		w.Hours = append(w.Hours, [2]int64{h.Unix(), int64(next.Sub(t).Seconds())})
		t = next
	}
	seqCounter++
	_, off := start.Zone()
	return Event{Seq: seqCounter, T: end.UnixMilli(), TZ: off / 60, Kind: KindWatch, Watch: w}
}

func TestSummaryWatchingRules(t *testing.T) {
	s := NewSummary()
	day := time.Date(2026, 5, 2, 22, 30, 0, 0, time.UTC)
	apply := func(e Event) { s.Apply(&e) }

	// Evening marathon: 3 episodes back to back.
	apply(watchEvent(day, 1400, 7, "1", true))
	apply(watchEvent(day.Add(25*time.Minute), 1400, 7, "2", true))
	apply(watchEvent(day.Add(50*time.Minute), 1400, 7, "3", true))
	// Rewatch of episode 1 and a glimpse.
	apply(watchEvent(day.Add(80*time.Minute), 1400, 7, "1", true))
	apply(watchEvent(day.Add(110*time.Minute), 10, 7, "4", false))

	a := s.Anime["a7"]
	if s.All.Sessions != 4 || s.All.Glimpses != 1 || s.All.Completed != 4 || s.All.Rewatched != 1 {
		t.Fatalf("totals: %+v", s.All)
	}
	if a.UniqueEps != 3 || a.Completed != 4 || a.Rewatched != 1 || a.Visits != 1 {
		t.Fatalf("anime: %+v", a)
	}
	if s.All.Marathons != 1 || s.All.Sittings != 1 || s.Records.MostEpisodesSitting.Count != 4 {
		t.Fatalf("marathon/sitting: %+v %+v", s.All, s.Records.MostEpisodesSitting)
	}
	if s.Episodes["a7:1"].Completed != 2 {
		t.Fatal("episode completions")
	}

	// The rewatch crossed midnight: its time is split across both days.
	d1, d2 := s.Days["2026-05-02"], s.Days["2026-05-03"]
	if d1 == nil || d2 == nil || d1.PlaySec+d2.PlaySec < 4*1400 {
		t.Fatalf("day split: %+v %+v", d1, d2)
	}

	// Already-applied events are ignored (replay safety).
	before := s.All
	e := watchEvent(day, 1400, 7, "9", true)
	e.Seq = 1
	s.Apply(&e)
	if s.All != before {
		t.Fatal("old sequence number re-applied")
	}
}

func TestSummaryYearsStreaksAndPeaks(t *testing.T) {
	s := NewSummary()
	base := time.Date(2026, 12, 29, 21, 0, 0, 0, time.UTC)
	for i := 0; i < 5; i++ { // Dec 29 .. Jan 2
		e := watchEvent(base.AddDate(0, 0, i), 1400, 10+i, "1", true)
		s.Apply(&e)
	}
	if s.Years[2026].Completed != 3 || s.Years[2027].Completed != 2 {
		t.Fatalf("years: 2026=%d 2027=%d", s.Years[2026].Completed, s.Years[2027].Completed)
	}
	cur, longest := s.WatchStreak("2027-01-03")
	if cur != 5 || longest != 5 {
		t.Fatalf("streak cur=%d longest=%d", cur, longest)
	}
	if cur, _ := s.WatchStreak("2027-01-10"); cur != 0 {
		t.Fatal("streak should have ended")
	}
	if s.PeakHour() != 21 {
		t.Fatalf("peak hour %d", s.PeakHour())
	}
	if top := s.TopAnime(2027, 1); len(top) != 1 {
		t.Fatalf("top: %v", top)
	}
	if m, _ := s.PeakMonth(2026); m != "2026-12" {
		t.Fatalf("peak month %s", m)
	}
}

func TestSummaryAppAndIntegrations(t *testing.T) {
	s := NewSummary()
	n := uint64(0)
	ev := func(kind string, fill func(*Event)) {
		n++
		e := Event{Seq: n, T: time.Date(2026, 6, 1, 10, 0, 0, 0, time.UTC).UnixMilli(), Kind: kind}
		if fill != nil {
			fill(&e)
		}
		s.Apply(&e)
	}
	ev(KindAppStart, func(e *Event) { e.App = &AppInfo{Version: "0.3.2", Autostart: true} })
	ev(KindAppStop, func(e *Event) { e.App = &AppInfo{Sec: 3600, Days: map[string]float64{"2026-06-01": 3600}} })
	ev(KindAppStart, func(e *Event) { e.App = &AppInfo{Version: "0.3.3"} })
	ev(KindAppUnclean, func(e *Event) { e.App = &AppInfo{Sec: 60} })
	ev(KindAniListSync, func(e *Event) {
		e.AniList = &AniListInfo{OK: true, StatusBefore: "CURRENT", StatusAfter: "COMPLETED", UserID: 5}
	})
	ev(KindAniListSync, func(e *Event) { e.AniList = &AniListInfo{OK: false, Error: "rate limited"} })
	ev(KindPartyStart, func(e *Event) { e.Party = &PartyInfo{Role: "host"} })
	ev(KindPartyEnd, func(e *Event) { e.Party = &PartyInfo{Role: "host", Sec: 5400, PeakViewers: 4} })
	ev(KindMangaChapter, func(e *Event) { e.Manga = &MangaInfo{MangaID: 3, Title: "M", Chapter: 12} })
	ev(KindMangaChapter, func(e *Event) { e.Manga = &MangaInfo{MangaID: 3, Title: "M", Chapter: 12} })

	if s.App.Launches != 2 || s.App.Autostarts != 1 || s.App.Updates != 1 || s.App.CleanStops != 1 || s.App.UncleanStops != 1 {
		t.Fatalf("app: %+v", s.App)
	}
	if s.Days["2026-06-01"].AppSec != 3600 {
		t.Fatal("app time per day")
	}
	if s.AniList.Syncs != 1 || s.AniList.SyncFails != 1 || s.AniList.Completions != 1 || s.AniList.StatusChanges["CURRENT>COMPLETED"] != 1 {
		t.Fatalf("anilist: %+v", s.AniList)
	}
	if s.Party.Hosted != 1 || s.Party.PeakViewers != 4 || s.Party.Longest.Sec != 5400 {
		t.Fatalf("party: %+v", s.Party)
	}
	m := s.Manga.Titles["s3"]
	if m.Reads != 2 || len(m.Chapters) != 1 {
		t.Fatalf("manga: %+v", m)
	}
}
