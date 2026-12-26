package wrapped

import (
	"testing"
	"time"
)

func TestWrappedDatesTable(t *testing.T) {
	d := wrappedDatesFor(2026)
	if d.PeriodStart != date(2026, 12, 27) || d.Cutoff != date(2026, 12, 27) || d.PeriodEnd != date(2027, 1, 15) {
		t.Errorf("2026 = %+v", d)
	}
	d = wrappedDatesFor(2027)
	if d.PeriodStart != date(2027, 12, 15) || d.Cutoff != date(2027, 12, 15) || d.PeriodEnd != date(2028, 1, 15) {
		t.Errorf("2027 = %+v", d)
	}
	w := wrappedDatesFor(2027).window(2027)
	if w.Year != 2027 || w.CutoffYear != 2027 || w.CutoffMonth != time.December || w.CutoffDay != 15 {
		t.Errorf("window = %+v", w)
	}
}

func TestWrappedYearFor(t *testing.T) {
	loc := time.FixedZone("", 60*60)
	at := func(y int, m time.Month, d, h, min int) time.Time { return time.Date(y, m, d, h, min, 0, 0, loc) }
	cases := []struct {
		now  time.Time
		year int
		ok   bool
	}{
		{at(2026, 12, 20, 12, 0), 0, false},  // before the first period
		{at(2026, 12, 26, 23, 59), 0, false}, // last minute before
		{at(2026, 12, 27, 0, 0), 2026, true}, // first minute
		{at(2027, 1, 3, 9, 0), 2026, true},   // early January belongs to last year
		{at(2027, 1, 15, 23, 59), 2026, true},
		{at(2027, 1, 16, 0, 0), 0, false}, // gone the day after the period end
		{at(2027, 6, 1, 0, 0), 0, false},
		{at(2027, 12, 14, 23, 59), 0, false},
		{at(2027, 12, 15, 0, 0), 2027, true}, // default rule
		{at(2028, 1, 3, 0, 0), 2027, true},
		{at(2028, 1, 16, 0, 0), 0, false},
		{at(2025, 12, 20, 0, 0), 0, false}, // no Wrapped before 2026
	}
	for _, c := range cases {
		y, _, ok := wrappedYearFor(c.now)
		if y != c.year || ok != c.ok {
			t.Errorf("wrappedYearFor(%v) = %d %v, want %d %v", c.now, y, ok, c.year, c.ok)
		}
	}
}

func TestWrappedNextBoundary(t *testing.T) {
	loc := time.FixedZone("", -5*60*60)
	cases := []struct{ now, want time.Time }{
		{time.Date(2026, 12, 20, 12, 0, 0, 0, loc), time.Date(2026, 12, 27, 0, 0, 0, 0, loc)},
		{time.Date(2026, 12, 27, 0, 0, 0, 0, loc), time.Date(2027, 1, 16, 0, 0, 0, 0, loc)},
		{time.Date(2027, 1, 16, 0, 0, 0, 0, loc), time.Date(2027, 12, 15, 0, 0, 0, 0, loc)},
		{time.Date(2027, 12, 31, 0, 0, 0, 0, loc), time.Date(2028, 1, 16, 0, 0, 0, 0, loc)},
	}
	for _, c := range cases {
		if got := wrappedNextBoundary(c.now); !got.Equal(c.want) {
			t.Errorf("next(%v) = %v, want %v", c.now, got, c.want)
		}
	}
}

func TestWrappedTestDates(t *testing.T) {
	loc := time.FixedZone("X", 3600)
	now := time.Date(2026, 12, 31, 23, 30, 0, 0, loc)
	d := wrappedTestDates(now)
	w := d.window(2026)
	if !w.Contains(now) || !w.Contains(time.Date(2026, 1, 1, 0, 0, 0, 0, loc)) {
		t.Error("today and 1 January must be in the test window")
	}
	if w.Contains(time.Date(2027, 1, 1, 0, 0, 0, 0, loc)) {
		t.Error("tomorrow must not be in the test window")
	}
	if d.Cutoff != date(2027, 1, 1) {
		t.Errorf("cutoff %v", d.Cutoff)
	}
}
