package stats

import (
	"sort"
	"time"
)

// Presence remembers when each watch party companion (someone who shared
// their AniList account) was in the room. It lives only in memory and keeps
// a day of history, enough to attribute sessions that end after a party.
// It isn't safe for concurrent use; the caller locks.
type Presence struct {
	people map[int]*presence
}

type presence struct {
	name  string
	host  bool
	since int64      // ms; 0 = not in the room now
	spans [][2]int64 // earlier stays in the room, ms
}

const (
	presenceKeep      = 24 * time.Hour
	presenceMaxSpans  = 64
	presenceMaxPeople = 200
)

// Update sets who is in the room now (nil: nobody, e.g. we left).
func (p *Presence) Update(people []Companion, now time.Time) {
	ms := now.UnixMilli()
	if p.people == nil {
		p.people = map[int]*presence{}
	}
	here := make(map[int]Companion, len(people))
	for _, c := range people {
		if c.ID > 0 {
			here[c.ID] = c
		}
	}
	for id, c := range p.people {
		if _, ok := here[id]; !ok && c.since != 0 {
			c.close(ms)
		}
	}
	for id, c := range here {
		pr := p.people[id]
		if pr == nil {
			if len(p.people) >= presenceMaxPeople {
				continue
			}
			pr = &presence{}
			p.people[id] = pr
		}
		pr.name, pr.host = c.Name, c.Host
		if pr.since == 0 {
			pr.since = ms
		}
	}
	p.prune(ms)
}

func (c *presence) close(now int64) {
	if now > c.since {
		if len(c.spans) >= presenceMaxSpans {
			c.spans = c.spans[1:]
		}
		c.spans = append(c.spans, [2]int64{c.since, now})
	}
	c.since = 0
}

func (p *Presence) prune(now int64) {
	cut := now - presenceKeep.Milliseconds()
	for id, c := range p.people {
		i := 0
		for i < len(c.spans) && c.spans[i][1] < cut {
			i++
		}
		c.spans = c.spans[i:]
		if c.since == 0 && len(c.spans) == 0 {
			delete(p.people, id)
		}
	}
}

// During returns who was in the room within [from, to] (ms), each with the
// seconds of that window they were there.
func (p *Presence) During(from, to int64, now time.Time) []Companion {
	if to <= from {
		return nil
	}
	nowMs := now.UnixMilli()
	var out []Companion
	for id, c := range p.people {
		var ms int64
		add := func(a, b int64) {
			a, b = max(a, from), min(b, to)
			if b > a {
				ms += b - a
			}
		}
		for _, s := range c.spans {
			add(s[0], s[1])
		}
		if c.since != 0 {
			add(c.since, nowMs)
		}
		if ms > 0 {
			out = append(out, Companion{ID: id, Name: c.name, Host: c.host, Sec: float64(ms) / 1000})
		}
	}
	sort.Slice(out, func(i, j int) bool { return out[i].ID < out[j].ID })
	return out
}

// ShareOf says who a finished session was watched with: each person gets
// the share of its playing time matching how much of the session they were
// in the room for (people there for under a second of it are left out).
func (p *Presence) ShareOf(w *WatchSession, now time.Time) []Companion {
	if w.End <= w.Start || w.PlaySec <= 0 {
		return nil
	}
	span := float64(w.End-w.Start) / 1000
	var out []Companion
	for _, c := range p.During(w.Start, w.End, now) {
		c.Sec = min(w.PlaySec, w.PlaySec*c.Sec/span)
		if c.Sec >= 1 {
			out = append(out, c)
		}
	}
	return out
}
