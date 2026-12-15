package stats

import (
	"bytes"
	"compress/gzip"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"sync"
	"sync/atomic"
	"time"
)

// Logf receives diagnostics (Koushin points it at koushin.log). Messages
// never contain key material or decrypted statistics.
var Logf = func(format string, args ...any) {}

func logf(format string, args ...any) { Logf("stats: "+format, args...) }

const (
	snapshotFile = "index.dat"
	markerFile   = "session.dat"
)

// Options tune the store. Zero values pick the defaults.
type Options struct {
	Tick          time.Duration    // uptime accounting + crash checkpoint (default 1 min)
	FlushEvery    time.Duration    // journal batching (default 30 s)
	SnapshotEvery time.Duration    // summary snapshot (default 15 min)
	Now           func() time.Time // clock, for tests
}

// ErrKeyMismatch means none of the existing statistics can be decrypted with
// this build's key. Nothing is touched; statistics stay off for this run.
var ErrKeyMismatch = errors.New("stats: existing statistics use a different key; leaving them untouched")

// keyMismatch reports whether journal files exist but not a single entry in
// any of them can be decrypted, which means a different key, not corruption.
func (s *Store) keyMismatch() bool {
	months, err := s.j.months()
	if err != nil || len(months) == 0 {
		return true // only an unreadable summary exists
	}
	readable, corrupt := 0, 0
	for _, m := range months {
		rs, err := s.j.readFile(s.j.path(m), func(Event) {})
		if err != nil {
			corrupt++
			continue
		}
		readable += rs.Events
		corrupt += rs.Corrupt
	}
	return readable == 0 && corrupt > 0
}

// Store records statistics events and keeps the aggregate summary. All state
// is owned by one goroutine; Record never blocks the caller.
type Store struct {
	dir   string
	codec *Codec
	opts  Options
	j     *journal
	sum   *Summary
	seq   uint64

	in      chan Event
	calls   chan func()
	quit    chan string
	done    chan struct{}
	dropped atomic.Uint64
	closed  atomic.Bool

	liveMu    sync.Mutex
	liveWatch map[string]*WatchSession
	liveManga *MangaInfo

	// App session (owned by the worker goroutine).
	sessionID string
	start     time.Time
	lastTick  time.Time
	uptime    float64
	mpvSec    float64
	days      map[string]float64

	pending      []Event
	lastFlush    time.Time
	lastSnapshot time.Time
	dirty        bool
}

// marker is the crash-recovery checkpoint for the running session.
type marker struct {
	SessionID string                   `json:"id"`
	Start     int64                    `json:"start"`
	LastAlive int64                    `json:"alive"`
	TZ        int                      `json:"z"`
	Uptime    float64                  `json:"uptime"`
	MpvSec    float64                  `json:"mpv"`
	Days      map[string]float64       `json:"days"`
	Watch     map[string]*WatchSession `json:"watch,omitempty"`
	Manga     *MangaInfo               `json:"manga,omitempty"`
}

type snapshotDoc struct {
	SavedAt int64    `json:"savedAt"`
	Summary *Summary `json:"summary"`
}

// Open loads (or rebuilds) the statistics in dir and starts recording. Any
// session that didn't shut down cleanly last time is recovered first.
func Open(dir string, codec *Codec, opts Options) (*Store, error) {
	if codec == nil {
		return nil, ErrNoKey
	}
	if opts.Tick <= 0 {
		opts.Tick = time.Minute
	}
	if opts.FlushEvery <= 0 {
		opts.FlushEvery = 30 * time.Second
	}
	if opts.SnapshotEvery <= 0 {
		opts.SnapshotEvery = 15 * time.Minute
	}
	if opts.Now == nil {
		opts.Now = time.Now
	}
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return nil, err
	}
	hideDir(dir)

	now := opts.Now()
	s := &Store{
		dir: dir, codec: codec, opts: opts, j: newJournal(dir, codec),
		in: make(chan Event, 512), calls: make(chan func()), quit: make(chan string), done: make(chan struct{}),
		liveWatch: map[string]*WatchSession{},
		sessionID: newID(), start: now, lastTick: now, days: map[string]float64{},
		lastFlush: now, lastSnapshot: now,
	}
	if err := s.load(); err != nil {
		return nil, err
	}
	s.recoverMarker()
	s.writeMarker(now)
	go s.run()
	return s, nil
}

// load reads the snapshot and replays any newer journal events. A missing,
// outdated or unreadable snapshot is rebuilt from the full journal.
func (s *Store) load() error {
	sum, savedAt, err := s.readSnapshot()
	if errors.Is(err, ErrAuth) && s.keyMismatch() {
		return ErrKeyMismatch
	}
	switch {
	case err == nil && sum.Version == SummaryVersion:
	case err == nil:
		logf("summary format %d is outdated, rebuilding from history", sum.Version)
		sum, savedAt = NewSummary(), 0
	case errors.Is(err, os.ErrNotExist):
		sum, savedAt = NewSummary(), 0
	default:
		p := filepath.Join(s.dir, snapshotFile)
		backup := fmt.Sprintf("%s.damaged-%d", p, time.Now().Unix())
		_ = os.Rename(p, backup)
		logf("summary unreadable (%v), kept as %s, rebuilding from history", err, filepath.Base(backup))
		sum, savedAt = NewSummary(), 0
	}
	s.sum = sum
	s.seq = sum.LastSeq

	months, err := s.j.months()
	if err != nil {
		return err
	}
	var events []Event
	for _, m := range months {
		p := s.j.path(m)
		if savedAt > 0 {
			// Only months written since the snapshot can hold newer events.
			if st, err := os.Stat(p); err == nil && st.ModTime().UnixMilli() < savedAt-60_000 {
				continue
			}
		}
		rs, err := s.j.readFile(p, func(e Event) {
			if e.Seq > sum.LastSeq {
				events = append(events, e)
			}
			if e.Seq > s.seq {
				s.seq = e.Seq
			}
		})
		if err != nil {
			logf("can't read %s: %v (file left untouched)", m, err)
			continue
		}
		if rs.Corrupt > 0 || rs.Torn {
			logf("%s: %d unreadable entries, torn end: %v (will be repaired on next write)", m, rs.Corrupt, rs.Torn)
		}
	}
	sortEvents(events)
	for i := range events {
		sum.Apply(&events[i])
	}
	if len(events) > 0 {
		s.dirty = true
	}
	return nil
}

func sortEvents(ev []Event) {
	// Insertion-friendly: journals are nearly sorted already.
	for i := 1; i < len(ev); i++ {
		for k := i; k > 0 && ev[k].Seq < ev[k-1].Seq; k-- {
			ev[k], ev[k-1] = ev[k-1], ev[k]
		}
	}
}

func (s *Store) readSnapshot() (*Summary, int64, error) {
	data, err := os.ReadFile(filepath.Join(s.dir, snapshotFile))
	if err != nil {
		return nil, 0, err
	}
	pt, err := s.codec.Open(kindSnapshot, data)
	if err != nil {
		return nil, 0, err
	}
	zr, err := gzip.NewReader(bytes.NewReader(pt))
	if err != nil {
		return nil, 0, fmt.Errorf("%w: %v", ErrFormat, err)
	}
	raw, err := io.ReadAll(io.LimitReader(zr, 256<<20))
	if err != nil {
		return nil, 0, fmt.Errorf("%w: %v", ErrFormat, err)
	}
	var doc snapshotDoc
	if err := json.Unmarshal(raw, &doc); err != nil || doc.Summary == nil {
		return nil, 0, fmt.Errorf("%w: bad summary", ErrFormat)
	}
	doc.Summary.init()
	return doc.Summary, doc.SavedAt, nil
}

func (s *Store) writeSnapshot(now time.Time) error {
	raw, err := json.Marshal(snapshotDoc{SavedAt: now.UnixMilli(), Summary: s.sum})
	if err != nil {
		return err
	}
	var buf bytes.Buffer
	zw := gzip.NewWriter(&buf)
	_, _ = zw.Write(raw)
	if err := zw.Close(); err != nil {
		return err
	}
	sealed, err := s.codec.Seal(kindSnapshot, buf.Bytes())
	if err != nil {
		return err
	}
	if err := writeFileAtomic(filepath.Join(s.dir, snapshotFile), sealed); err != nil {
		return err
	}
	s.dirty = false
	s.lastSnapshot = now
	return nil
}

// recoverMarker turns a leftover checkpoint (Koushin didn't shut down
// cleanly) into an "unclean stop" plus the sessions that were in progress.
func (s *Store) recoverMarker() {
	p := filepath.Join(s.dir, markerFile)
	data, err := os.ReadFile(p)
	if err != nil {
		return
	}
	pt, err := s.codec.Open(kindMarker, data)
	var m marker
	if err == nil {
		err = json.Unmarshal(pt, &m)
	}
	if err != nil {
		backup := fmt.Sprintf("%s.damaged-%d", p, time.Now().Unix())
		_ = os.Rename(p, backup)
		logf("crash checkpoint unreadable (%v), kept as %s", err, filepath.Base(backup))
		return
	}
	for _, w := range m.Watch {
		if w != nil && w.PlaySec >= MinSessionSec {
			w.EndReason = "recovered"
			s.apply(Event{Kind: KindWatch, T: w.End, TZ: m.TZ, Watch: w})
		}
	}
	if m.Manga != nil && m.Manga.Chapters > 0 {
		s.apply(Event{Kind: KindMangaSession, T: m.LastAlive, TZ: m.TZ, Manga: m.Manga})
	}
	s.apply(Event{Kind: KindAppUnclean, T: m.LastAlive, TZ: m.TZ, App: &AppInfo{
		SessionID: m.SessionID, Start: m.Start, Sec: m.Uptime, MpvSec: m.MpvSec, Days: m.Days, Reason: "no clean shutdown",
	}})
	_ = os.Remove(p)
	s.flush(s.opts.Now())
}

func (s *Store) writeMarker(now time.Time) {
	m := marker{
		SessionID: s.sessionID, Start: s.start.UnixMilli(), LastAlive: now.UnixMilli(), TZ: tzOffset(now),
		Uptime: s.uptime, MpvSec: s.mpvSec, Days: s.days,
	}
	s.liveMu.Lock()
	if len(s.liveWatch) > 0 {
		m.Watch = make(map[string]*WatchSession, len(s.liveWatch))
		for k, v := range s.liveWatch {
			if v != nil {
				m.Watch[k] = v
			}
		}
	}
	m.Manga = s.liveManga
	s.liveMu.Unlock()
	raw, err := json.Marshal(&m)
	if err != nil {
		return
	}
	sealed, err := s.codec.Seal(kindMarker, raw)
	if err != nil {
		return
	}
	if err := writeFileAtomic(filepath.Join(s.dir, markerFile), sealed); err != nil {
		logf("checkpoint: %v", err)
	}
}

// Record queues an event. It never blocks; if the queue is somehow full the
// event is dropped (and counted) rather than slowing playback down.
func (s *Store) Record(e Event) {
	if s == nil || s.closed.Load() {
		return
	}
	if e.T == 0 {
		e.T = s.opts.Now().UnixMilli()
	}
	select {
	case s.in <- e:
	default:
		s.dropped.Add(1)
	}
}

// SetLiveWatch publishes the in-progress session for a slot ("mpv",
// "party"...), so it can be recovered after a crash. nil clears the slot.
func (s *Store) SetLiveWatch(slot string, w *WatchSession) {
	if s == nil {
		return
	}
	s.liveMu.Lock()
	if w == nil {
		delete(s.liveWatch, slot)
	} else {
		s.liveWatch[slot] = w
	}
	s.liveMu.Unlock()
}

// SetLiveManga publishes the in-progress reading session (nil clears it).
func (s *Store) SetLiveManga(m *MangaInfo) {
	if s == nil {
		return
	}
	s.liveMu.Lock()
	s.liveManga = m
	s.liveMu.Unlock()
}

// View runs fn with the current summary, on the store's goroutine (so fn
// must not call back into the store). The summary must not be kept after fn
// returns.
func (s *Store) View(fn func(*Summary)) {
	if s == nil {
		return
	}
	done := make(chan struct{})
	select {
	case s.calls <- func() { fn(s.sum); close(done) }:
		<-done
	case <-s.done:
		fn(s.sum)
	}
}

// Events calls fn for every journal event with from <= T < to, oldest first.
// Pending events are written first so the history is complete.
func (s *Store) Events(from, to time.Time, fn func(Event)) error {
	if s == nil {
		return ErrNoKey
	}
	select {
	case s.calls <- func() { s.flush(s.opts.Now()) }:
	case <-s.done:
	}
	return ReadEvents(s.dir, s.codec, from, to, fn)
}

// ReadEvents reads history straight from a statistics folder. It is safe to
// use while a Store is running on the same folder (journals are append-only).
func ReadEvents(dir string, codec *Codec, from, to time.Time, fn func(Event)) error {
	j := newJournal(dir, codec)
	months, err := j.months()
	if err != nil {
		return err
	}
	lo, hi := monthName(from.AddDate(0, -1, 0)), monthName(to.AddDate(0, 1, 0))
	var events []Event
	for _, m := range months {
		if m < lo || m > hi {
			continue
		}
		if _, err := j.readFile(j.path(m), func(e Event) {
			if e.T >= from.UnixMilli() && e.T < to.UnixMilli() {
				events = append(events, e)
			}
		}); err != nil {
			return err
		}
	}
	sortEvents(events)
	for _, e := range events {
		fn(e)
	}
	return nil
}

// Dropped reports how many events were dropped because the queue was full.
func (s *Store) Dropped() uint64 {
	if s == nil {
		return 0
	}
	return s.dropped.Load()
}

// Close records the clean shutdown, writes everything to disk and stops.
func (s *Store) Close() {
	if s == nil || !s.closed.CompareAndSwap(false, true) {
		return
	}
	s.quit <- "exit"
	<-s.done
}

func (s *Store) run() {
	defer close(s.done)
	tick := time.NewTicker(s.opts.Tick)
	defer tick.Stop()
	for {
		select {
		case e := <-s.in:
			s.apply(e)
			if len(s.pending) >= 64 {
				s.flush(s.opts.Now())
			}
		case fn := <-s.calls:
			fn()
		case <-tick.C:
			s.onTick(s.opts.Now())
		case reason := <-s.quit:
			s.shutdown(reason)
			return
		}
	}
}

// apply assigns the next sequence number and folds the event in.
func (s *Store) apply(e Event) {
	e.V = EventVersion
	if e.TZ == 0 {
		e.TZ = tzOffset(time.UnixMilli(e.T))
	}
	s.seq++
	e.Seq = s.seq
	if e.Kind == KindMpvDisconnect && e.App != nil {
		s.mpvSec += e.App.Sec
	}
	s.sum.Apply(&e)
	s.pending = append(s.pending, e)
	s.dirty = true
}

// accountUptime credits awake time since the last tick. A gap much longer
// than the tick means the computer slept; only one tick is credited.
func (s *Store) accountUptime(now time.Time) {
	gap := now.Sub(s.lastTick)
	s.lastTick = now
	if gap <= 0 {
		return
	}
	credit := gap
	if gap > 3*s.opts.Tick {
		credit = s.opts.Tick
		s.apply(Event{Kind: KindSleep, T: now.UnixMilli(), App: &AppInfo{Sec: round1((gap - s.opts.Tick).Seconds())}})
	}
	sec := credit.Seconds()
	s.uptime += sec
	s.days[now.Format("2006-01-02")] += sec
}

func (s *Store) onTick(now time.Time) {
	s.accountUptime(now)
	if len(s.pending) > 0 && now.Sub(s.lastFlush) >= s.opts.FlushEvery {
		s.flush(now)
	}
	if s.dirty && now.Sub(s.lastSnapshot) >= s.opts.SnapshotEvery {
		if err := s.writeSnapshot(now); err != nil {
			logf("snapshot: %v", err)
		}
	}
	s.writeMarker(now)
}

func (s *Store) flush(now time.Time) {
	s.lastFlush = now
	if len(s.pending) == 0 {
		return
	}
	if err := s.j.append(s.pending); err != nil {
		logf("journal write failed (will retry): %v", err)
		return
	}
	s.pending = s.pending[:0]
}

func (s *Store) shutdown(reason string) {
	// Take whatever is still queued.
	for {
		select {
		case e := <-s.in:
			s.apply(e)
			continue
		default:
		}
		break
	}
	now := s.opts.Now()
	s.accountUptime(now)
	s.liveMu.Lock()
	s.liveWatch = map[string]*WatchSession{}
	s.liveManga = nil
	s.liveMu.Unlock()
	s.apply(Event{Kind: KindAppStop, T: now.UnixMilli(), App: &AppInfo{
		SessionID: s.sessionID, Start: s.start.UnixMilli(), Sec: round1(s.uptime), MpvSec: round1(s.mpvSec),
		Days: roundDays(s.days), Reason: reason,
	}})
	s.flush(now)
	if len(s.pending) > 0 {
		// Couldn't write the journal: keep the checkpoint so nothing is lost.
		s.writeMarker(now)
		return
	}
	if err := s.writeSnapshot(now); err != nil {
		logf("snapshot: %v", err)
	}
	_ = os.Remove(filepath.Join(s.dir, markerFile))
}

func roundDays(d map[string]float64) map[string]float64 {
	out := make(map[string]float64, len(d))
	for k, v := range d {
		out[k] = round1(v)
	}
	return out
}

func tzOffset(t time.Time) int {
	_, off := t.Local().Zone()
	return off / 60
}
