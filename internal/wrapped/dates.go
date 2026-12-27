package wrapped

// dates.go is the per-year date table for Koushin Wrapped.
//
// Each Wrapped covers its own year only. For year Y:
//   - data counts from 1 Jan Y 00:00 up to the cutoff 00:00 (local time);
//   - the tray item can show from the period start through the period end
//     (inclusive: it disappears at 00:00 the day after).
//
// The default rule is cutoff = period start = 15 Dec Y, period end = 15 Jan
// Y+1. Exceptions are listed by year.

import (
	"time"

	"koushin/internal/stats"
)

// wrappedFirstYear is the first year with a Wrapped.
const wrappedFirstYear = 2026

type civilDate struct {
	Y int
	M time.Month
	D int
}

func date(y int, m time.Month, d int) civilDate { return civilDate{y, m, d} }

// at returns 00:00 of the date in loc.
func (c civilDate) at(loc *time.Location) time.Time { return time.Date(c.Y, c.M, c.D, 0, 0, 0, 0, loc) }

func (c civilDate) String() string { return c.at(time.UTC).Format("2006-01-02") }

type wrappedDates struct {
	PeriodStart civilDate // the tray item can show from 00:00 of this date…
	Cutoff      civilDate // data counts until 00:00 of this date (exclusive)
	PeriodEnd   civilDate // …through the end of this date
}

// wrappedExceptions overrides the default rule for some years.
var wrappedExceptions = map[int]wrappedDates{
	// Koushin statistics only exist from 15 Dec 2026 (0.3.3), so the first
	// Wrapped waits until 27 Dec to include those days. It's a first try, so
	// it also ends sooner.
	2026: {PeriodStart: date(2026, 12, 27), Cutoff: date(2026, 12, 27), PeriodEnd: date(2027, 1, 3)},
}

// wrappedDatesFor returns the dates of year's Wrapped.
func wrappedDatesFor(year int) wrappedDates {
	if d, ok := wrappedExceptions[year]; ok {
		return d
	}
	return wrappedDates{
		PeriodStart: date(year, 12, 15),
		Cutoff:      date(year, 12, 15),
		PeriodEnd:   date(year+1, 1, 15),
	}
}

// window is the data window of year's Wrapped, for the statistics.
func (d wrappedDates) window(year int) stats.YearWindow {
	return stats.YearWindow{Year: year, CutoffYear: d.Cutoff.Y, CutoffMonth: d.Cutoff.M, CutoffDay: d.Cutoff.D}
}

// inPeriod reports whether t (in its own zone) is inside the period.
func (d wrappedDates) inPeriod(t time.Time) bool {
	loc := t.Location()
	return !t.Before(d.PeriodStart.at(loc)) && t.Before(d.PeriodEnd.at(loc).AddDate(0, 0, 1))
}

// wrappedYearFor returns the Wrapped whose period includes now, if any.
func wrappedYearFor(now time.Time) (year int, d wrappedDates, ok bool) {
	for y := now.Year(); y >= now.Year()-1; y-- {
		if y < wrappedFirstYear {
			continue
		}
		if d := wrappedDatesFor(y); d.inPeriod(now) {
			return y, d, true
		}
	}
	return 0, wrappedDates{}, false
}

// wrappedNextBoundary returns the next moment after now when a period starts
// or ends, so the tray item is re-evaluated then (and not before).
func wrappedNextBoundary(now time.Time) time.Time {
	loc := now.Location()
	var next time.Time
	for y := now.Year() - 1; y <= now.Year()+1; y++ {
		if y < wrappedFirstYear {
			continue
		}
		d := wrappedDatesFor(y)
		for _, b := range []time.Time{d.PeriodStart.at(loc), d.PeriodEnd.at(loc).AddDate(0, 0, 1)} {
			if b.After(now) && (next.IsZero() || b.Before(next)) {
				next = b
			}
		}
	}
	return next
}
