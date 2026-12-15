package stats

import (
	"encoding/json"
	"fmt"
	"reflect"
	"testing"
	"time"
)

func TestPresence(t *testing.T) {
	t0 := time.Date(2026, 12, 15, 20, 0, 0, 0, time.UTC)
	at := func(min int) time.Time { return t0.Add(time.Duration(min) * time.Minute) }
	ivan := Companion{ID: 1, Name: "Ivan", Host: true}
	helder := Companion{ID: 2, Name: "Helder"}

	var p Presence
	p.Update([]Companion{ivan}, at(0))
	p.Update([]Companion{ivan, helder}, at(10)) // Helder joins at 10
	p.Update([]Companion{ivan}, at(20))         // and leaves at 20
	p.Update(nil, at(30))                       // we leave at 30

	// A 24-minute episode from 0 to 24, 20 minutes of it playing.
	w := &WatchSession{Start: at(0).UnixMilli(), End: at(24).UnixMilli(), PlaySec: 1200}
	with := p.ShareOf(w, at(40))
	if len(with) != 2 || with[0].ID != 1 || with[1].ID != 2 {
		t.Fatalf("with: %+v", with)
	}
	if with[0].Sec != 1200 || !with[0].Host || with[0].Name != "Ivan" {
		t.Fatalf("ivan: %+v", with[0])
	}
	if want := 1200 * 10.0 / 24; with[1].Sec < want-0.01 || with[1].Sec > want+0.01 {
		t.Fatalf("helder: %+v want %.1f", with[1], want)
	}

	// The party as a whole: Ivan 30 min, Helder 10 min.
	room := p.During(at(0).UnixMilli(), at(30).UnixMilli(), at(40))
	if len(room) != 2 || room[0].Sec != 1800 || room[1].Sec != 600 {
		t.Fatalf("room: %+v", room)
	}

	// Someone still in the room counts up to now.
	p.Update([]Companion{helder}, at(50))
	if r := p.During(at(50).UnixMilli(), at(60).UnixMilli(), at(55)); len(r) != 1 || r[0].Sec != 300 {
		t.Fatalf("live: %+v", r)
	}

	// After a day, old stays are forgotten.
	p.Update(nil, at(60))
	p.Update(nil, at(60+25*60))
	if len(p.people) != 0 {
		t.Fatalf("not pruned: %d", len(p.people))
	}
}

func TestSummaryPeople(t *testing.T) {
	s := NewSummary()
	end := time.Date(2026, 12, 15, 21, 0, 0, 0, time.UTC).UnixMilli()
	seq := uint64(0)
	add := func(e Event) {
		seq++
		e.V, e.Seq = EventVersion, seq
		if e.T == 0 {
			e.T = end
		}
		s.Apply(&e)
	}
	ep := func(n string, done bool, with ...Companion) {
		add(Event{Kind: KindWatch, Watch: &WatchSession{
			Start: end - 1500_000, End: end, Title: "Frieren", Episode: n, Party: "viewer",
			PlaySec: 1400, ContentSec: 1400, Duration: 1420, Completed: done, With: with,
		}})
	}
	ep("1", true, Companion{ID: 1, Name: "Ivan", Sec: 1400}, Companion{ID: 2, Name: "Helder", Sec: 500})
	ep("2", true, Companion{ID: 1, Name: "ivan_new", Sec: 1400})
	ep("3", false, Companion{ID: 2, Name: "Helder", Sec: 1400})
	add(Event{Kind: KindPartyEnd, Party: &PartyInfo{Role: "viewer", Sec: 5000,
		People: []Companion{{ID: 1, Name: "ivan_new", Host: true, Sec: 5000}, {ID: 2, Name: "Helder", Sec: 2000}}}})

	ivan, helder := s.People[1], s.People[2]
	if ivan == nil || helder == nil {
		t.Fatalf("people: %+v", s.People)
	}
	if ivan.Name != "ivan_new" || ivan.PlaySec != 2800 || ivan.Sessions != 2 || ivan.Completed != 2 ||
		ivan.Parties != 1 || ivan.Hosted != 1 || ivan.RoomSec != 5000 {
		t.Fatalf("ivan: %+v", ivan)
	}
	if helder.PlaySec != 1900 || helder.Sessions != 2 || helder.Completed != 1 || helder.Hosted != 0 {
		t.Fatalf("helder: %+v", helder)
	}
	if y := ivan.Years[2026]; y == nil || y.PlaySec != 2800 || y.Parties != 1 {
		t.Fatalf("ivan 2026: %+v", y)
	}
	if top := s.TopPeople(2026, 5); len(top) != 2 || top[0] != 1 {
		t.Fatalf("top: %v", top)
	}
	// The JSON snapshot round-trips (int map keys).
	if err := roundTripSummary(s); err != nil {
		t.Fatal(err)
	}
}

func roundTripSummary(s *Summary) error {
	raw, err := json.Marshal(s)
	if err != nil {
		return err
	}
	var back Summary
	if err := json.Unmarshal(raw, &back); err != nil {
		return err
	}
	if !reflect.DeepEqual(back.People, s.People) {
		return fmt.Errorf("people changed in JSON: %s", raw)
	}
	return nil
}
