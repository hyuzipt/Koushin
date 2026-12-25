package stats

import (
	"bytes"
	"errors"
	"os"
	"testing"
	"time"
)

var window2026 = YearWindow{Year: 2026, CutoffYear: 2026, CutoffMonth: time.December, CutoffDay: 27}

func TestWrappedSaveLoad(t *testing.T) {
	dir := t.TempDir()
	c := testCodec(t)
	if WrappedExists(dir, 2026) {
		t.Fatal("exists before saving")
	}
	if _, err := LoadWrapped(dir, c, 2026); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("missing file: err = %v, want ErrNotExist", err)
	}
	plain := bytes.Repeat([]byte(`{"schema":1,"year":2026}`), 1000)
	if err := SaveWrapped(dir, c, 2026, plain); err != nil {
		t.Fatal(err)
	}
	if !WrappedExists(dir, 2026) {
		t.Fatal("not saved")
	}
	got, err := LoadWrapped(dir, c, 2026)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(got, plain) {
		t.Fatal("round trip changed the data")
	}
	// The file is encrypted and compressed: the plaintext isn't in it.
	raw, _ := os.ReadFile(wrappedPath(dir, 2026))
	if bytes.Contains(raw, []byte("schema")) || len(raw) >= len(plain) {
		t.Fatalf("file isn't encrypted/compressed (%d bytes)", len(raw))
	}
	// A frozen Wrapped is not a journal month.
	months, _ := newJournal(dir, c).months()
	if len(months) != 0 {
		t.Fatalf("journal sees %v", months)
	}
	// Tampering is detected.
	raw[len(raw)-1] ^= 1
	_ = os.WriteFile(wrappedPath(dir, 2026), raw, 0o600)
	if _, err := LoadWrapped(dir, c, 2026); !errors.Is(err, ErrAuth) {
		t.Fatalf("tampered: err = %v, want ErrAuth", err)
	}
	if err := RemoveWrapped(dir, 2026); err != nil || WrappedExists(dir, 2026) {
		t.Fatalf("remove: %v", err)
	}
	if err := RemoveWrapped(dir, 2026); err != nil {
		t.Fatalf("remove twice: %v", err)
	}
}

func TestYearWindowZones(t *testing.T) {
	lisbon := time.FixedZone("", 0)
	tokyo := time.FixedZone("", 9*60*60)
	ny := time.FixedZone("", -5*60*60)
	cases := []struct {
		t    time.Time
		want bool
	}{
		{time.Date(2026, 1, 1, 0, 0, 0, 0, lisbon), true},
		{time.Date(2025, 12, 31, 23, 59, 59, 0, lisbon), false},
		{time.Date(2026, 12, 26, 23, 59, 59, 0, lisbon), true},
		{time.Date(2026, 12, 27, 0, 0, 0, 0, lisbon), false},
		// The same instant is inside in New York and outside in Tokyo.
		{time.Date(2026, 12, 26, 20, 0, 0, 0, ny), true},
		{time.Date(2026, 12, 26, 20, 0, 0, 0, ny).In(tokyo), false},
		{time.Date(2026, 1, 1, 0, 30, 0, 0, tokyo), true},
	}
	for _, c := range cases {
		if got := window2026.Contains(c.t); got != c.want {
			t.Errorf("Contains(%v) = %v, want %v", c.t, got, c.want)
		}
	}
	// Events are judged in the zone they were recorded in.
	inst := time.Date(2026, 12, 27, 1, 0, 0, 0, time.FixedZone("", 60*60)) // 00:00 UTC
	e := Event{T: inst.UnixMilli(), TZ: 60}
	if window2026.ContainsEvent(&e) {
		t.Error("event at 01:00 local on the cutoff day counted")
	}
	e.TZ = -60 // the same instant was 23:00 on 26 Dec where it was recorded
	if !window2026.ContainsEvent(&e) {
		t.Error("event at 23:00 local before the cutoff not counted")
	}
}

func yearWatch(start time.Time, playSec float64, ani int, ep string, done bool) Event {
	_, off := start.Zone()
	end := start.Add(time.Duration(playSec * float64(time.Second)))
	ws := &WatchSession{
		ID: start.String(), Start: start.UnixMilli(), End: end.UnixMilli(),
		AniID: ani, Title: "Show", Episode: ep, PlaySec: playSec, ContentSec: playSec,
		Completed: done,
	}
	// Hour buckets, as the tracker writes them.
	for t := start; t.Before(end); {
		h := t.Truncate(time.Hour)
		next := h.Add(time.Hour)
		if next.After(end) {
			next = end
		}
		ws.Hours = append(ws.Hours, [2]int64{h.Unix(), int64(next.Sub(t).Seconds())})
		t = next
	}
	return Event{T: ws.End, TZ: off / 60, Kind: KindWatch, Watch: ws}
}

func TestBuildKoushinYear(t *testing.T) {
	z := time.FixedZone("", 0)
	events := []Event{
		{T: time.Date(2026, 12, 15, 9, 0, 0, 0, z).UnixMilli(), Kind: KindAppStart},
		// Before the window (a different year): only history.
		yearWatch(time.Date(2025, 6, 1, 20, 0, 0, 0, z), 1400, 1, "1", true),
		// In the window.
		yearWatch(time.Date(2026, 12, 20, 23, 30, 0, 0, z), 1400, 1, "1", true), // rewatch of ep 1
		yearWatch(time.Date(2026, 12, 21, 0, 0, 0, 0, z), 1400, 1, "2", true),
		yearWatch(time.Date(2026, 12, 21, 0, 25, 0, 0, z), 1400, 1, "3", true),
		yearWatch(time.Date(2026, 12, 21, 12, 0, 0, 0, z), 10, 2, "1", false), // glimpse
		// Crosses the cutoff: only the part before 27 Dec 00:00 counts.
		yearWatch(time.Date(2026, 12, 26, 23, 50, 0, 0, z), 1200, 2, "1", true),
		// After the cutoff.
		yearWatch(time.Date(2026, 12, 28, 20, 0, 0, 0, z), 1400, 2, "2", true),
		{T: time.Date(2026, 12, 22, 9, 0, 0, 0, z).UnixMilli(), Kind: KindAppUnclean,
			App: &AppInfo{Sec: 3600, Days: map[string]float64{"2026-12-21": 3000, "2026-12-30": 600}}},
	}
	sortEvents(events)
	ky := BuildKoushinYear(events, window2026)

	if want := time.Date(2025, 6, 1, 20, 0, 0, 0, z).Add(1400 * time.Second).UnixMilli(); ky.FirstEvent != want {
		t.Errorf("FirstEvent = %d, want %d", ky.FirstEvent, want)
	}
	// 3 × 1400 + the 10 s glimpse (still playing time) + 600 s before the cutoff.
	if want := 3*1400.0 + 10 + 600; ky.PlaySec != want {
		t.Errorf("PlaySec = %v, want %v", ky.PlaySec, want)
	}
	if ky.Sessions != 3 { // the cutoff-crossing session ended after the cutoff
		t.Errorf("Sessions = %d, want 3", ky.Sessions)
	}
	if ky.Completed != 3 || ky.Rewatched != 1 {
		t.Errorf("Completed/Rewatched = %d/%d, want 3/1", ky.Completed, ky.Rewatched)
	}
	if ky.Days["2026-12-26"] != 600 || ky.Days["2026-12-27"] != 0 {
		t.Errorf("cutoff day split wrong: %v", ky.Days)
	}
	if ky.Hours[23] != 1400+600 { // 23:30-23:53 on the 20th + 23:50-24:00 on the 26th
		t.Errorf("Hours[23] = %v", ky.Hours[23])
	}
	if len(ky.Anime) != 1 || ky.Anime[0].AniID != 1 || ky.Anime[0].UniqueEps != 3 {
		t.Errorf("Anime = %+v", ky.Anime)
	}
	if ky.LongestSitting.Completed != 3 || ky.Marathons != 1 {
		t.Errorf("sitting = %+v, marathons %d", ky.LongestSitting, ky.Marathons)
	}
	if ky.Launches != 1 || ky.Crashes != 1 || ky.AppSec != 3000 {
		t.Errorf("app: launches %d crashes %d appSec %v", ky.Launches, ky.Crashes, ky.AppSec)
	}
	if got := ky.LateShare(); got < 0.99 || got >= 1 { // all but the 10 s glimpse at noon
		t.Errorf("LateShare = %v", got)
	}
	if ky.PeakHour() != 0 && ky.PeakHour() != 23 {
		t.Errorf("PeakHour = %d", ky.PeakHour())
	}
}

func TestBuildKoushinYearEmpty(t *testing.T) {
	ky := BuildKoushinYear(nil, window2026)
	if ky.PlaySec != 0 || ky.FirstEvent != 0 || ky.PeakHour() != -1 || ky.LateShare() != 0 {
		t.Fatalf("empty year: %+v", ky)
	}
}
