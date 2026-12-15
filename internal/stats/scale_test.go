package stats

import (
	"os"
	"path/filepath"
	"runtime"
	"testing"
	"time"
)

func TestScaleFiveYears(t *testing.T) {
	if testing.Short() {
		t.Skip()
	}
	dir, c := t.TempDir(), testCodec(t)
	s := openTest(t, dir, c)
	start := time.Date(2022, 1, 1, 20, 0, 0, 0, time.UTC)
	n := 0
	for d := 0; d < 5*365; d++ {
		for e := 0; e < 8; e++ { // 8 episodes/day ≈ 2900/year
			ev := watchEvent(start.AddDate(0, 0, d).Add(time.Duration(e)*25*time.Minute), 1400, 1+(d/7)%400, string(rune('0'+e)), true)
			ev.Seq = 0
			ev.Watch.FileName = "[SubsPlease] Some Anime Title - 05 (1080p) [ABCDEF12].mkv"
			s.Record(ev)
			n++
			if n%100 == 0 {
				time.Sleep(5 * time.Millisecond)
			}
		}
	}
	time.Sleep(200 * time.Millisecond)
	s.Close()
	t.Logf("burst writer dropped %d of %d events (queue full)", s.Dropped(), n)

	var total int64
	filepath.Walk(dir, func(p string, info os.FileInfo, _ error) error {
		if !info.IsDir() {
			total += info.Size()
		}
		return nil
	})
	snap, _ := os.Stat(filepath.Join(dir, snapshotFile))
	t0 := time.Now()
	s = openTest(t, dir, c)
	openDur := time.Since(t0)
	var sessions int
	s.View(func(x *Summary) { sessions = x.All.Sessions })
	t1 := time.Now()
	s.View(func(x *Summary) { s.writeSnapshot(time.Now()) })
	snapDur := time.Since(t1)
	var ms runtime.MemStats
	runtime.GC()
	runtime.ReadMemStats(&ms)
	s.Close()
	t.Logf("%d sessions (%d dropped) | disk %.1f MB (summary %.0f KB) | open %v | snapshot write %v | heap %.1f MB",
		sessions, s.Dropped(), float64(total)/1e6, float64(snap.Size())/1e3, openDur.Round(time.Millisecond), snapDur.Round(time.Millisecond), float64(ms.HeapAlloc)/1e6)
}
