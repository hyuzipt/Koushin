package stats

import (
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"
)

func openTest(t *testing.T, dir string, c *Codec) *Store {
	t.Helper()
	s, err := Open(dir, c, Options{Tick: 20 * time.Millisecond, FlushEvery: time.Millisecond, SnapshotEvery: time.Hour})
	if err != nil {
		t.Fatal(err)
	}
	return s
}

func totals(s *Store) (out Totals) {
	s.View(func(sum *Summary) { out = sum.All })
	return
}

func recordWatches(s *Store, n int, start time.Time) {
	for i := 0; i < n; i++ {
		e := watchEvent(start.Add(time.Duration(i)*time.Hour), 1400, 1+i%3, string(rune('1'+i%9)), true)
		e.Seq = 0
		s.Record(e)
	}
}

func TestStorePersistAndRebuild(t *testing.T) {
	dir, c := t.TempDir(), testCodec(t)
	s := openTest(t, dir, c)
	recordWatches(s, 10, time.Now().Add(-48*time.Hour))
	s.Close()
	want := totals(s)
	if want.Sessions != 10 {
		t.Fatalf("sessions %d", want.Sessions)
	}

	// Plaintext must not appear anywhere on disk.
	filepath.Walk(dir, func(p string, info os.FileInfo, _ error) error {
		if !info.IsDir() {
			b, _ := os.ReadFile(p)
			if strings.Contains(string(b), "Show") || strings.Contains(string(b), "play") {
				t.Fatalf("plaintext in %s", p)
			}
		}
		return nil
	})

	s = openTest(t, dir, c)
	if got := totals(s); got.Sessions != 10 || got.Launches != want.Launches {
		t.Fatalf("after reopen: %+v", got)
	}
	s.Close()

	// Losing the summary loses nothing: it's rebuilt from the history.
	os.Remove(filepath.Join(dir, snapshotFile))
	s = openTest(t, dir, c)
	if got := totals(s); got.Sessions != 10 || got.Completed != want.Completed {
		t.Fatalf("after rebuild: %+v", got)
	}
	var seen int
	s.Events(time.Now().Add(-72*time.Hour), time.Now().Add(time.Hour), func(e Event) {
		if e.Kind == KindWatch {
			seen++
		}
	})
	s.Close()
	if seen != 10 {
		t.Fatalf("history has %d watch events", seen)
	}
}

func TestStoreCrashRecovery(t *testing.T) {
	dir, c := t.TempDir(), testCodec(t)
	s := openTest(t, dir, c)
	recordWatches(s, 2, time.Now().Add(-5*time.Hour))
	live := watchEvent(time.Now().Add(-10*time.Minute), 600, 42, "5", false).Watch
	s.SetLiveWatch("mpv", live)
	time.Sleep(150 * time.Millisecond) // let a few ticks write the journal + checkpoint

	s.Close()

	// Simulate a later run that crashed: its checkpoint is left behind.
	crashed := &Store{dir: dir, codec: c, sessionID: "crashed", start: time.Now().Add(-time.Hour),
		days: map[string]float64{"2026-01-01": 50}, liveWatch: map[string]*WatchSession{"mpv": live}}
	crashed.uptime = 3000
	crashed.writeMarker(time.Now())

	s = openTest(t, dir, c)
	var sum Summary
	s.View(func(x *Summary) { sum = *x })
	s.Close()
	if sum.App.UncleanStops != 1 {
		t.Fatalf("unclean stops = %d", sum.App.UncleanStops)
	}
	if sum.Anime["a42"] == nil || sum.Anime["a42"].PlaySec != 600 {
		t.Fatal("in-progress session not recovered")
	}
	if _, err := os.Stat(filepath.Join(dir, markerFile)); !os.IsNotExist(err) {
		t.Fatal("checkpoint should be removed after a clean close")
	}
}

func TestStoreCorruptionHandling(t *testing.T) {
	dir, c := t.TempDir(), testCodec(t)
	var logs []string
	var mu sync.Mutex
	Logf = func(f string, a ...any) { mu.Lock(); logs = append(logs, f); mu.Unlock() }
	defer func() { Logf = func(string, ...any) {} }()

	s := openTest(t, dir, c)
	recordWatches(s, 6, time.Now().Add(-10*time.Hour))
	s.Close()

	months, _ := newJournal(dir, c).months()
	jp := filepath.Join(dir, months[len(months)-1]+journalExt)
	orig, _ := os.ReadFile(jp)

	// 1. Tampered entry + torn tail (power loss mid-write).
	bad := append([]byte(nil), orig...)
	bad[headerSize+40] ^= 0xFF
	bad = append(bad, 0x10, 0x00, 0x00, 0x00, 1, 2, 3)
	os.WriteFile(jp, bad, 0o600)
	// 2. Tampered summary.
	sp := filepath.Join(dir, snapshotFile)
	sb, _ := os.ReadFile(sp)
	sb[len(sb)-3] ^= 0xFF
	os.WriteFile(sp, sb, 0o600)

	s = openTest(t, dir, c)
	got := totals(s)
	if got.Sessions != 5 {
		t.Fatalf("expected 5 readable sessions after tampering one, got %d", got.Sessions)
	}
	recordWatches(s, 1, time.Now()) // forces a repair of the damaged month
	s.Close()

	ents, _ := os.ReadDir(dir)
	var damaged []string
	for _, e := range ents {
		if strings.Contains(e.Name(), ".damaged-") {
			damaged = append(damaged, e.Name())
		}
	}
	if len(damaged) < 2 {
		t.Fatalf("originals must be kept, found %v", damaged)
	}
	for _, d := range damaged {
		if strings.HasPrefix(d, months[len(months)-1]) {
			if b, _ := os.ReadFile(filepath.Join(dir, d)); string(b) != string(bad) {
				t.Fatal("damaged journal was modified")
			}
		}
	}
	s = openTest(t, dir, c)
	if got := totals(s); got.Sessions != 6 {
		t.Fatalf("after repair: %d sessions", got.Sessions)
	}
	s.Close()
	if len(logs) == 0 {
		t.Fatal("problems should be logged")
	}
	for _, l := range logs {
		if strings.Contains(strings.ToLower(l), "key=") {
			t.Fatal("log mentions key material")
		}
	}

	// A different key must refuse to open and leave every file untouched.
	before := dirSnapshot(t, dir)
	other, _ := NewCodec(1, testKey(t, 77))
	if _, err := Open(dir, other, Options{}); err != ErrKeyMismatch {
		t.Fatalf("wrong key: %v", err)
	}
	if after := dirSnapshot(t, dir); after != before {
		t.Fatal("files changed after opening with the wrong key")
	}
}

func dirSnapshot(t *testing.T, dir string) string {
	t.Helper()
	var b strings.Builder
	ents, _ := os.ReadDir(dir)
	for _, e := range ents {
		data, _ := os.ReadFile(filepath.Join(dir, e.Name()))
		b.WriteString(e.Name() + ":" + string(data) + "\n")
	}
	return b.String()
}

func TestStoreSummaryMigration(t *testing.T) {
	dir, c := t.TempDir(), testCodec(t)
	s := openTest(t, dir, c)
	recordWatches(s, 3, time.Now().Add(-3*time.Hour))
	s.Close()

	// Pretend the snapshot was written by an older aggregation version.
	old := NewSummary()
	old.Version = 0
	old.LastSeq = 999999
	s2 := &Store{dir: dir, codec: c, sum: old}
	if err := s2.writeSnapshot(time.Now()); err != nil {
		t.Fatal(err)
	}
	s = openTest(t, dir, c)
	if got := totals(s); got.Sessions != 3 {
		t.Fatalf("outdated summary should be rebuilt from history, got %d sessions", got.Sessions)
	}
	s.Close()
}

func TestStoreConcurrentUse(t *testing.T) {
	dir, c := t.TempDir(), testCodec(t)
	s := openTest(t, dir, c)
	var wg sync.WaitGroup
	for g := 0; g < 8; g++ {
		wg.Add(1)
		go func(g int) {
			defer wg.Done()
			for i := 0; i < 50; i++ {
				s.Record(Event{Kind: KindSetting, Setting: &SettingInfo{Key: "k", Value: i%2 == 0}})
				s.SetLiveWatch("mpv", &WatchSession{PlaySec: float64(i)})
				if i%10 == 0 {
					s.View(func(sum *Summary) { _ = sum.Settings["k"] })
				}
			}
		}(g)
	}
	wg.Wait()
	s.Close()
	s.Record(Event{Kind: KindSetting}) // after close: ignored, no panic
	var n int
	s.View(func(sum *Summary) { n = sum.Settings["k"] })
	if n+int(s.Dropped()) != 400 {
		t.Fatalf("settings changes %d (+%d dropped), want 400", n, s.Dropped())
	}
}

func TestStoreSleepDetection(t *testing.T) {
	dir, c := t.TempDir(), testCodec(t)
	clock := time.Now()
	var mu sync.Mutex
	now := func() time.Time { mu.Lock(); defer mu.Unlock(); return clock }
	s, err := Open(dir, c, Options{Tick: time.Hour, Now: now}) // ticks driven manually below
	if err != nil {
		t.Fatal(err)
	}
	step := func(d time.Duration) {
		mu.Lock()
		clock = clock.Add(d)
		mu.Unlock()
		done := make(chan struct{})
		s.calls <- func() { s.onTick(now()); close(done) }
		<-done
	}
	step(time.Minute)
	step(time.Minute)
	step(8 * time.Hour) // overnight sleep
	step(time.Minute)
	s.Close()
	var sum Summary
	s.View(func(x *Summary) { sum = *x })
	if sum.App.Sleeps != 1 {
		t.Fatalf("sleeps = %d", sum.App.Sleeps)
	}
	if sum.App.UptimeSec > 5*3600 || sum.App.UptimeSec < 3*60 {
		t.Fatalf("uptime %.0f s should exclude the sleep", sum.App.UptimeSec)
	}
}
