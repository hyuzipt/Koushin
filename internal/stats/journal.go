package stats

import (
	"bufio"
	"encoding/binary"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"
)

// The journal is the permanent history: one append-only file per UTC month
// ("2026-12.dat"). Old months are never rewritten, so damage to one file can
// only ever affect that month.

const journalExt = ".dat"

type journal struct {
	dir      string
	codec    *Codec
	verified map[string]bool // files checked (and repaired if needed) this run
}

// ReadStats describes what was found while reading a journal file.
type ReadStats struct {
	Events  int
	Corrupt int  // frames that failed authentication and were skipped
	Torn    bool // the file ends in an incomplete frame (e.g. power loss mid-write)
}

func newJournal(dir string, c *Codec) *journal {
	return &journal{dir: dir, codec: c, verified: map[string]bool{}}
}

func monthName(t time.Time) string { return t.UTC().Format("2006-01") }

func (j *journal) path(month string) string { return filepath.Join(j.dir, month+journalExt) }

// months lists the journal months present, oldest first.
func (j *journal) months() ([]string, error) {
	ents, err := os.ReadDir(j.dir)
	if err != nil {
		if errors.Is(err, os.ErrNotExist) {
			return nil, nil
		}
		return nil, err
	}
	var out []string
	for _, e := range ents {
		n := e.Name()
		if e.IsDir() || !strings.HasSuffix(n, journalExt) {
			continue
		}
		m := strings.TrimSuffix(n, journalExt)
		if _, err := time.Parse("2006-01", m); err == nil {
			out = append(out, m)
		}
	}
	sort.Strings(out)
	return out, nil
}

// append writes events to their month files and flushes them to disk.
func (j *journal) append(events []Event) error {
	byMonth := map[string][][]byte{}
	var order []string
	h := j.codec.header(kindJournal)
	for i := range events {
		pt, err := json.Marshal(&events[i])
		if err != nil {
			return err
		}
		f, err := j.codec.sealFrame(h, pt)
		if err != nil {
			return err
		}
		m := monthName(time.UnixMilli(events[i].T))
		if _, ok := byMonth[m]; !ok {
			order = append(order, m)
		}
		byMonth[m] = append(byMonth[m], f)
	}
	for _, m := range order {
		if err := j.appendFrames(m, byMonth[m]); err != nil {
			return err
		}
	}
	return nil
}

func (j *journal) appendFrames(month string, frames [][]byte) error {
	p := j.path(month)
	if !j.verified[p] {
		if err := j.verifyOrRepair(p); err != nil {
			return err
		}
		j.verified[p] = true
	}
	f, err := os.OpenFile(p, os.O_WRONLY|os.O_APPEND|os.O_CREATE, 0o600)
	if err != nil {
		return err
	}
	defer f.Close()
	st, err := f.Stat()
	if err != nil {
		return err
	}
	w := bufio.NewWriter(f)
	if st.Size() == 0 {
		_, _ = w.Write(j.codec.header(kindJournal))
	}
	for _, fr := range frames {
		if _, err := w.Write(fr); err != nil {
			return err
		}
	}
	if err := w.Flush(); err != nil {
		return err
	}
	return f.Sync()
}

// verifyOrRepair makes sure new frames can be appended to a month file. If
// the file ends in a torn frame (or is otherwise damaged), the original is
// kept as "<name>.damaged-<time>" and a clean copy with every readable event
// takes its place. Nothing is ever deleted.
func (j *journal) verifyOrRepair(p string) error {
	data, err := os.ReadFile(p)
	if errors.Is(err, os.ErrNotExist) || (err == nil && len(data) == 0) {
		return nil
	}
	if err != nil {
		return err
	}
	var good [][]byte
	rs, rerr := j.scan(data, func(_ Event, raw []byte) { good = append(good, raw) })
	if rerr == nil && !rs.Torn && rs.Corrupt == 0 {
		return nil
	}
	backup := fmt.Sprintf("%s.damaged-%d", p, time.Now().Unix())
	if err := os.Rename(p, backup); err != nil {
		return fmt.Errorf("stats: keeping damaged journal %s: %w", filepath.Base(p), err)
	}
	var buf []byte
	buf = append(buf, j.codec.header(kindJournal)...)
	for _, g := range good {
		buf = append(buf, g...)
	}
	if err := writeFileAtomic(p, buf); err != nil {
		return err
	}
	repairNote := fmt.Sprintf("repaired %s: kept %d events, %d unreadable, torn tail: %v (original kept as %s)",
		filepath.Base(p), len(good), rs.Corrupt, rs.Torn, filepath.Base(backup))
	if rerr != nil {
		repairNote += " (" + rerr.Error() + ")"
	}
	logf("%s", repairNote)
	return nil
}

// readFile calls fn for every readable event in a month file.
func (j *journal) readFile(p string, fn func(Event)) (ReadStats, error) {
	data, err := os.ReadFile(p)
	if err != nil {
		return ReadStats{}, err
	}
	return j.scan(data, func(e Event, _ []byte) { fn(e) })
}

// scan parses a journal file. raw is the complete frame (length prefix
// included), so readable frames can be copied as-is during a repair.
func (j *journal) scan(data []byte, fn func(e Event, raw []byte)) (ReadStats, error) {
	var rs ReadStats
	if len(data) < headerSize {
		rs.Torn = len(data) > 0
		return rs, nil
	}
	hdr := data[:headerSize]
	aead, err := j.codec.parseHeader(hdr, kindJournal)
	if err != nil {
		return rs, err
	}
	off := headerSize
	for off < len(data) {
		if len(data)-off < 4 {
			rs.Torn = true
			break
		}
		n := int(binary.LittleEndian.Uint32(data[off : off+4]))
		if n < nonceSize+aead.Overhead() || n > maxFrameSize {
			// The length itself is damaged; frames after this can't be located.
			rs.Corrupt++
			rs.Torn = true
			break
		}
		if len(data)-off-4 < n {
			rs.Torn = true
			break
		}
		raw := data[off : off+4+n]
		pt, err := openFrame(aead, hdr, raw[4:])
		off += 4 + n
		if err != nil {
			rs.Corrupt++
			continue
		}
		var e Event
		if json.Unmarshal(pt, &e) != nil {
			rs.Corrupt++
			continue
		}
		rs.Events++
		fn(e, raw)
	}
	return rs, nil
}

// writeFileAtomic writes data to a temporary file and renames it into place,
// so readers only ever see the old or the new complete file.
func writeFileAtomic(p string, data []byte) error {
	tmp := p + ".tmp"
	f, err := os.OpenFile(tmp, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, 0o600)
	if err != nil {
		return err
	}
	if _, err := f.Write(data); err != nil {
		f.Close()
		os.Remove(tmp)
		return err
	}
	if err := f.Sync(); err != nil {
		f.Close()
		os.Remove(tmp)
		return err
	}
	if err := f.Close(); err != nil {
		os.Remove(tmp)
		return err
	}
	if err := os.Rename(tmp, p); err != nil { // replaces p atomically, also on Windows
		os.Remove(tmp)
		return err
	}
	return nil
}
