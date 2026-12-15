package stats

import (
	"math"
	"testing"
	"time"
)

// player simulates mpv being polled every 250 ms.
type player struct {
	t      *Tracker
	now    time.Time
	key    string
	pos    float64
	dur    float64
	speed  float64
	paused bool
	ended  []*WatchSession
}

func newPlayer(key string, dur float64) *player {
	return &player{t: &Tracker{}, now: time.Date(2026, 3, 14, 20, 0, 0, 0, time.UTC), key: key, dur: dur, speed: 1}
}

func (p *player) obs() {
	if w := p.t.Observe(Obs{Now: p.now, Key: p.key, Pos: p.pos, Dur: p.dur, Speed: p.speed, Paused: p.paused}); w != nil {
		p.ended = append(p.ended, w)
	}
}

// play advances real time by sec, polling every 250 ms.
func (p *player) play(sec float64) {
	steps := int(math.Round(sec / 0.25))
	for i := 0; i < steps; i++ {
		p.now = p.now.Add(250 * time.Millisecond)
		if !p.paused {
			p.pos = math.Min(p.pos+0.25*p.speed, p.dur)
		}
		p.obs()
	}
}

func (p *player) end(reason string) *WatchSession {
	return p.t.End(p.now, reason)
}

func near(t *testing.T, name string, got, want, tol float64) {
	t.Helper()
	if math.Abs(got-want) > tol {
		t.Fatalf("%s = %.2f, want %.2f ± %.2f", name, got, want, tol)
	}
}

func TestTrackerFullEpisode(t *testing.T) {
	p := newPlayer("ep1.mkv", 1440)
	p.obs()
	p.t.SetMeta("ep1.mkv", Meta{AniID: 1, Title: "Show", Episode: "1"})
	p.play(1440)
	w := p.end("idle")
	near(t, "play", w.PlaySec, 1440, 2)
	near(t, "content", w.ContentSec, 1440, 2)
	near(t, "coverage", w.Coverage, 1, 0.01)
	if !w.Completed || !w.ReachedEnd || w.Title != "Show" || w.AniID != 1 || w.EndReason != "idle" {
		t.Fatalf("bad session: %+v", w)
	}
	var hours int64
	for _, h := range w.Hours {
		hours += h[1]
	}
	near(t, "hour buckets", float64(hours), w.PlaySec, 2)
}

func TestTrackerPauseSleepAndFreeze(t *testing.T) {
	p := newPlayer("ep.mkv", 1440)
	p.obs()
	p.play(300)
	p.paused = true
	p.play(600) // paused 10 minutes
	p.paused = false
	p.play(60)

	// The computer sleeps for 2 hours while playing: mpv doesn't advance.
	p.now = p.now.Add(2 * time.Hour)
	p.pos += 0.2
	p.obs()
	p.play(60)

	// The app's loop is blocked for 45 s (e.g. AniList lookup) while mpv keeps playing.
	p.now = p.now.Add(45 * time.Second)
	p.pos += 45
	p.obs()
	w := p.end("idle")

	near(t, "play", w.PlaySec, 300+60+60+45, 3)
	near(t, "paused", w.PausedSec, 600, 2)
	if w.Pauses != 1 {
		t.Fatalf("pauses = %d", w.Pauses)
	}
	if w.Completed {
		t.Fatal("not watched to 80%")
	}
}

func TestTrackerSpeedSeekRestart(t *testing.T) {
	p := newPlayer("ep.mkv", 1440)
	p.speed = 2
	p.obs()
	p.play(720) // whole episode at 2x
	w := p.end("idle")
	near(t, "play at 2x", w.PlaySec, 720, 2)
	near(t, "content at 2x", w.ContentSec, 1440, 3)
	if w.SpeedMax != 2 || !w.Completed {
		t.Fatalf("speed/completed: %+v", w)
	}

	p = newPlayer("ep.mkv", 1440)
	p.obs()
	p.play(10)
	p.pos += 90 // skip the opening
	p.play(1340)
	w = p.end("idle")
	if w.SeeksFwd != 1 {
		t.Fatalf("seeks fwd = %d", w.SeeksFwd)
	}
	near(t, "skipped", w.SeekFwdSec, 90, 1)
	near(t, "coverage", w.Coverage, (1440-90)/1440.0, 0.01)

	p = newPlayer("ep.mkv", 1440)
	p.obs()
	p.play(700)
	p.pos = 0 // start over
	p.play(30)
	p.pos -= 20 // rewind a scene
	p.play(10)
	w = p.end("idle")
	if w.Restarts != 1 || w.SeeksBack != 1 {
		t.Fatalf("restarts=%d seeksBack=%d", w.Restarts, w.SeeksBack)
	}
}

func TestTrackerSeekToEndIsNotCompletion(t *testing.T) {
	p := newPlayer("ep.mkv", 1440)
	p.obs()
	p.play(60)
	p.pos = 1300 // jump near the end and close right away
	p.obs()
	w := p.end("mpv-closed")
	if w.Completed {
		t.Fatal("a seek alone must not complete an episode")
	}
	// Watching after the seek does count (same rule as the AniList sync).
	p = newPlayer("ep.mkv", 1440)
	p.obs()
	p.play(60)
	p.pos = 1100
	p.play(60)
	if w = p.end("idle"); !w.Completed {
		t.Fatal("played past 80% after a seek")
	}
}

func TestTrackerFileChangeLongPauseAndNoise(t *testing.T) {
	p := newPlayer("ep1.mkv", 1440)
	p.obs()
	p.play(100)
	p.key, p.pos = "ep2.mkv", 0
	p.obs()
	if len(p.ended) != 1 || p.ended[0].EndReason != "file-change" {
		t.Fatalf("file change: %+v", p.ended)
	}
	near(t, "ep1 play", p.ended[0].PlaySec, 100, 1)

	p.play(50)
	p.paused = true
	p.play(float64(LongPause/time.Second) + 10)
	if len(p.ended) != 2 || p.ended[1].EndReason != "long-pause" {
		t.Fatalf("long pause: %d sessions", len(p.ended))
	}
	near(t, "long pause paused", p.ended[1].PausedSec, LongPause.Seconds(), 1)
	if p.t.Active() {
		t.Fatal("must wait for resume")
	}
	p.paused = false
	p.play(20)
	if !p.t.Active() || p.t.Live() == nil {
		t.Fatal("resume starts a new session")
	}

	q := newPlayer("x.mkv", 1440)
	q.obs()
	q.play(2)
	if q.end("idle") != nil {
		t.Fatal("2 s session should be dropped")
	}
}

func TestTrackerAllocs(t *testing.T) {
	tr := &Tracker{}
	now := time.Now()
	pos := 0.0
	tr.Observe(Obs{Now: now, Key: "k", Dur: 1e9})
	allocs := testing.AllocsPerRun(10000, func() {
		now = now.Add(250 * time.Millisecond)
		pos += 0.25
		tr.Observe(Obs{Now: now, Key: "k", Pos: pos, Dur: 1e9, Speed: 1})
	})
	if allocs > 0.1 {
		t.Fatalf("Observe allocates %.2f times per call", allocs)
	}
}

func BenchmarkTrackerObserve(b *testing.B) {
	tr := &Tracker{}
	now := time.Now()
	pos := 0.0
	for i := 0; i < b.N; i++ {
		now = now.Add(250 * time.Millisecond)
		pos += 0.25
		tr.Observe(Obs{Now: now, Key: "k", Pos: pos, Dur: 1e12, Speed: 1})
	}
}
