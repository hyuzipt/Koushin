package main

// wrapped_more.go builds the pages made from the details of the year: the
// AniList ones (calendar, fastest finish, tags, crew…) and Koushin's own
// habits (speed, pauses, openings…). Every section stays nil when there
// isn't enough data for it, and its page is then skipped.

import (
	"fmt"
	"math"
	"sort"
	"strings"
	"time"

	"koushin/internal/stats"
)

// more builds the AniList pages that need the year's shows.
func (b *wrappedBuilder) more(anime []*yearEntry, byMedia map[int][]alAct) {
	b.fast(anime, byMedia)
	b.gems(anime)
	b.stayed(anime)
	b.decades(anime)
	b.crew(anime)
	b.tags(anime)
	b.backlog(anime, byMedia)
	b.simulcast(byMedia)
	b.movies(anime)
	b.sameVoice(anime)
	b.covers(anime)
}

// calendar counts every day of the year: episodes logged on AniList, or the
// minutes Koushin played without an account.
func (b *wrappedBuilder) calendar() {
	from := time.Date(b.in.Year, 1, 1, 0, 0, 0, 0, time.UTC)
	c := b.in.Dates.Cutoff
	n := int(time.Date(c.Y, c.M, c.D, 0, 0, 0, 0, time.UTC).Sub(from).Hours() / 24)
	cal := &wCalendar{Source: srcAniList, Unit: "episodes", Days: make([]int, n)}
	add := func(y int, m time.Month, d, v int) {
		if i := int(time.Date(y, m, d, 0, 0, 0, 0, time.UTC).Sub(from).Hours() / 24); i >= 0 && i < n {
			cal.Days[i] += v
		}
	}
	if b.in.AniList != nil {
		for _, a := range b.activities() {
			if a.Type != "ANIME_LIST" || !b.inWindowUnix(a.CreatedAt) {
				continue
			}
			y, m, d := time.Unix(a.CreatedAt, 0).In(b.loc).Date()
			switch k, f, t := classifyActivity(a); k {
			case "progress", "rewatch":
				add(y, m, d, t-f+1)
			case "completed": // the last episode is logged as "completed"
				add(y, m, d, 1)
			}
		}
	} else if ky := b.in.Koushin; ky != nil {
		cal.Source, cal.Unit = srcKoushin, "minutes"
		for day, sec := range ky.Days {
			if t, err := time.Parse("2006-01-02", day); err == nil && sec >= 60 {
				add(t.Year(), t.Month(), t.Day(), int(math.Round(sec/60)))
			}
		}
	}
	run := 0
	for i, v := range cal.Days {
		if v == 0 {
			run = 0
			continue
		}
		cal.Active++
		if v > cal.Days[cal.Best] {
			cal.Best = i
		}
		if run++; run > cal.Streak {
			cal.Streak, cal.StreakFrom = run, i-run+1
		}
	}
	if cal.Active >= 5 {
		b.doc.Calendar = cal
	}
}

func fuzzyDay(f alFuzzy) (time.Time, bool) {
	if f.Year == nil || f.Month == nil || f.Day == nil || *f.Year <= 0 || *f.Month <= 0 || *f.Day <= 0 {
		return time.Time{}, false
	}
	return time.Date(*f.Year, time.Month(*f.Month), *f.Day, 0, 0, 0, 0, time.UTC), true
}

func dayOf(t time.Time) time.Time {
	y, m, d := t.Date()
	return time.Date(y, m, d, 0, 0, 0, 0, time.UTC)
}

// firstWatched is the day a show was started: the date on the list, else the
// day episode 1 was logged.
func firstWatched(e *alEntry, acts []alAct) (time.Time, bool) {
	if t, ok := fuzzyDay(e.StartedAt); ok {
		return t, true
	}
	for _, a := range acts {
		if a.kind == "progress" {
			return dayOf(a.at), a.from == 1
		}
	}
	return time.Time{}, false
}

// fast finds the shows of 10+ episodes finished the quickest, by episodes a
// day. Shows added to the list in one go after watching them don't count.
func (b *wrappedBuilder) fast(anime []*yearEntry, byMedia map[int][]alAct) {
	type pick struct {
		y    *yearEntry
		days int
	}
	var picks []pick
	for _, y := range anime {
		m := &y.e.Media
		if !y.completed || y.compEst || y.rewatched || !y.started || m.Episodes < 10 || !b.showable(y) {
			continue
		}
		acts := byMedia[m.ID]
		start, ok := firstWatched(y.e, acts)
		if !ok {
			continue
		}
		end, ok := fuzzyDay(y.e.CompletedAt)
		logged := 0
		for _, a := range acts {
			if a.kind == "progress" {
				logged++
			}
			if a.kind == "completed" && !ok {
				end, ok = dayOf(a.at), true
			}
		}
		if !ok || end.Before(start) {
			continue
		}
		days := int(end.Sub(start).Hours()/24) + 1
		if days <= 2 && logged < 3 && !b.koushinWatched(m.ID) {
			continue // probably logged afterwards
		}
		if float64(m.Episodes)*minutesPerEpisode(m) > float64(days)*18*60 {
			continue // can't have been watched in that time
		}
		picks = append(picks, pick{y, days})
	}
	if len(picks) == 0 {
		return
	}
	pace := func(p pick) float64 { return float64(p.y.e.Media.Episodes) / float64(p.days) }
	sort.SliceStable(picks, func(i, j int) bool {
		if a, c := pace(picks[i]), pace(picks[j]); a != c {
			return a > c
		}
		return picks[i].y.e.Media.ID < picks[j].y.e.Media.ID
	})
	f := &wFast{Source: srcAniList}
	for _, p := range picks[:min(4, len(picks))] {
		f.Items = append(f.Items, wFastItem{Media: b.use(p.y, "a"), Episodes: p.y.e.Media.Episodes, Days: p.days})
	}
	b.doc.Fast = f
}

func (b *wrappedBuilder) gems(anime []*yearEntry) {
	var rare, pop *yearEntry
	g := &wGems{Source: srcAniList}
	for _, y := range b.ranked(anime) {
		p := y.e.Media.Popularity
		if p <= 0 {
			continue
		}
		g.Shows++
		if p < 10000 {
			g.Under++
		}
		if rare == nil || p < rare.e.Media.Popularity {
			rare = y
		}
		if pop == nil || p > pop.e.Media.Popularity {
			pop = y
		}
	}
	if g.Shows < 5 || rare == pop {
		return
	}
	g.Rare = wPopular{b.use(rare, "a"), rare.e.Media.Popularity}
	g.Popular = wPopular{b.use(pop, "a"), pop.e.Media.Popularity}
	b.doc.Gems = g
}

// stayed finds the finished shows most people drop, of everyone who started.
func (b *wrappedBuilder) stayed(anime []*yearEntry) {
	type pick struct {
		y     *yearEntry
		share float64
	}
	var picks []pick
	for _, y := range anime {
		d := b.in.AniList.Details[y.e.Media.ID]
		if d == nil || !y.completed || !b.showable(y) {
			continue
		}
		dropped, started := 0, 0
		for _, s := range d.Stats.StatusDistribution {
			switch s.Status {
			case aniStatusPlanning:
				continue
			case aniStatusDropped:
				dropped = s.Amount
			}
			started += s.Amount
		}
		if started >= 500 && dropped > 0 {
			picks = append(picks, pick{y, float64(dropped) / float64(started)})
		}
	}
	sort.SliceStable(picks, func(i, j int) bool { return picks[i].share > picks[j].share })
	if len(picks) < 3 || picks[0].share < 0.04 {
		return
	}
	s := &wStayed{Source: srcAniList}
	for _, p := range picks[:min(4, len(picks))] {
		s.Items = append(s.Items, wStayedItem{b.use(p.y, "a"), round3(p.share)})
	}
	b.doc.Stayed = s
}

func (b *wrappedBuilder) decades(anime []*yearEntry) {
	var oldest *yearEntry
	by, shows := map[int]int{}, 0
	first, last := 0, 0
	for _, y := range b.ranked(anime) {
		yr := y.e.Media.StartDate.Year
		if yr <= 0 {
			continue
		}
		shows++
		d := yr / 10 * 10
		by[d]++
		if first == 0 || d < first {
			first = d
		}
		last = max(last, d)
		if oldest == nil || yr < oldest.e.Media.StartDate.Year {
			oldest = y
		}
	}
	if shows < 3 || oldest.e.Media.StartDate.Year >= b.in.Year {
		return
	}
	d := &wDecades{Source: srcAniList, Oldest: b.use(oldest, "a"), Year: oldest.e.Media.StartDate.Year}
	for k := first; k <= last; k += 10 {
		d.Items = append(d.Items, wDecade{k, by[k]})
	}
	b.doc.Decades = d
}

// crew finds the director and the composer behind the most shows.
func (b *wrappedBuilder) crew(anime []*yearEntry) {
	type agg struct {
		p  alPerson
		ys []*yearEntry
	}
	dirs, comps := map[int]*agg{}, map[int]*agg{}
	for _, y := range b.ranked(anime) {
		c := b.in.AniList.Credits[y.e.Media.ID]
		if c == nil {
			continue
		}
		for _, e := range c.Staff.Edges {
			role, _, _ := strings.Cut(e.Role, "(") // "Director (eps 1-12)"
			var m map[int]*agg
			switch strings.ToLower(strings.TrimSpace(role)) {
			case "director", "chief director", "series director":
				m = dirs
			case "music", "music composer":
				m = comps
			default:
				continue
			}
			a := m[e.Node.ID]
			if a == nil {
				a = &agg{p: e.Node}
				m[e.Node.ID] = a
			}
			if len(a.ys) == 0 || a.ys[len(a.ys)-1] != y {
				a.ys = append(a.ys, y)
			}
		}
	}
	best := func(m map[int]*agg) *wCredit {
		var top *agg
		mins := func(a *agg) (s float64) {
			for _, y := range a.ys {
				s += y.minutes
			}
			return
		}
		for _, a := range m {
			if top == nil || len(a.ys) > len(top.ys) || len(a.ys) == len(top.ys) && (mins(a) > mins(top) || mins(a) == mins(top) && a.p.ID < top.p.ID) {
				top = a
			}
		}
		if top == nil || len(top.ys) < 2 {
			return nil
		}
		c := &wCredit{Name: top.p.Name.Full, Shows: len(top.ys), Image: b.personImage(top.p)}
		for _, y := range top.ys[:min(3, len(top.ys))] {
			c.Media = append(c.Media, b.use(y, "a"))
		}
		return c
	}
	c := &wCrew{Source: srcAniList, Director: best(dirs), Composer: best(comps)}
	if c.Director != nil || c.Composer != nil {
		b.doc.Crew = c
	}
}

// personImage registers a person's photo, unless it's AniList's placeholder.
func (b *wrappedBuilder) personImage(p alPerson) string {
	if strings.Contains(p.Image.Large, "default") {
		return ""
	}
	return b.image(fmt.Sprintf("p%d", p.ID), p.Image.Large)
}

// tags counts the AniList tags of the year's shows. Spoiler and adult tags
// never appear, nor the ones that say little ("Male Protagonist").
func (b *wrappedBuilder) tags(anime []*yearEntry) {
	t := &wTags{Source: srcAniList}
	shows, weight := map[string]int{}, map[string]int{}
	for _, y := range b.ranked(anime) {
		d := b.in.AniList.Details[y.e.Media.ID]
		if d == nil || len(d.Tags) == 0 {
			continue
		}
		t.Of++
		for _, g := range d.Tags {
			if g.Rank < 50 || g.IsAdult || g.IsGeneralSpoiler || g.IsMediaSpoiler ||
				strings.HasPrefix(g.Category, "Cast") || g.Category == "Demographic" || g.Category == "Technical" || g.Category == "Sexual Content" || g.Name == "Heterosexual" {
				continue
			}
			shows[g.Name]++
			weight[g.Name] += g.Rank
		}
	}
	for name, n := range shows {
		if n >= 2 {
			t.Items = append(t.Items, wTag{name, n})
		}
	}
	if t.Of < 5 || len(t.Items) < 3 {
		return
	}
	sort.Slice(t.Items, func(i, j int) bool {
		a, c := t.Items[i], t.Items[j]
		if a.Shows != c.Shows {
			return a.Shows > c.Shows
		}
		if weight[a.Name] != weight[c.Name] {
			return weight[a.Name] > weight[c.Name]
		}
		return a.Name < c.Name
	})
	t.Items = t.Items[:min(10, len(t.Items))]
	b.doc.Tags = t
}

// backlog compares what was put on Planning this year with what was started
// after waiting on the list for at least a day.
func (b *wrappedBuilder) backlog(anime []*yearEntry, byMedia map[int][]alAct) {
	bl := &wBacklog{Source: srcAniList}
	added := map[int]bool{}
	for _, a := range b.activities() {
		if a.Type == "ANIME_LIST" && b.inWindowUnix(a.CreatedAt) && strings.Contains(strings.ToLower(a.Status), "plans to watch") {
			added[a.Media.ID] = true
		}
	}
	list := b.in.AniList.Anime
	imports := importedAt(list)
	for i := range list {
		e := &list[i]
		if e.Status != aniStatusPlanning {
			continue
		}
		bl.Waiting++
		if !imports[e.ID] && b.inWindowUnix(e.CreatedAt) {
			added[e.Media.ID] = true
		}
	}
	bl.Added = len(added)
	var longest *yearEntry
	for _, y := range anime {
		if !y.started || y.e.CreatedAt <= 0 {
			continue
		}
		start, ok := firstWatched(y.e, byMedia[y.e.Media.ID])
		if !ok {
			continue
		}
		wait := int(start.Sub(dayOf(time.Unix(y.e.CreatedAt, 0).In(b.loc))).Hours() / 24)
		if wait < 1 {
			continue
		}
		bl.Started++
		if wait > bl.Days && b.showable(y) {
			longest, bl.Days = y, wait
		}
	}
	if bl.Added+bl.Started < 3 {
		return
	}
	if longest != nil {
		bl.Longest = b.use(longest, "a")
	}
	b.doc.Backlog = bl
}

// simulcast measures how soon episodes were logged after they aired in
// Japan, for the ones logged within a week.
func (b *wrappedBuilder) simulcast(byMedia map[int][]alAct) {
	s := &wSimulcast{Source: srcAniList}
	var waits []float64
	entries := map[int]*alEntry{}
	for i := range b.in.AniList.Anime {
		entries[b.in.AniList.Anime[i].Media.ID] = &b.in.AniList.Anime[i]
	}
	best := math.Inf(1)
	var fastest *alEntry
	ids := make([]int, 0, len(b.in.AniList.Airing))
	for id := range b.in.AniList.Airing {
		ids = append(ids, id)
	}
	sort.Ints(ids)
	for _, id := range ids {
		e := entries[id]
		if e == nil || e.Media.IsAdult && !b.adult {
			continue
		}
		counted, seen := false, map[int]bool{}
		for _, a := range byMedia[id] {
			ep := 0
			switch {
			case a.kind == "progress":
				ep = a.to // of a range, only the last one was just watched
			case a.kind == "completed" && !b.rewatchEnd[a.a.ID]:
				ep = e.Media.Episodes
			}
			aired := b.in.AniList.Airing[id][ep]
			if ep == 0 || aired == 0 || seen[ep] {
				continue
			}
			seen[ep] = true
			w := a.at.Sub(time.Unix(aired, 0)).Hours()
			if w < 0 || w > 7*24 {
				continue
			}
			counted = true
			waits = append(waits, w)
			if w < best {
				best, fastest = w, e
				s.Minutes = int(math.Round(w * 60))
				s.Fastest = &wMoment{Episode: fmt.Sprint(ep), Date: a.at.Format("2006-01-02")}
			}
		}
		if counted {
			s.Shows++
		}
	}
	if len(waits) < 5 {
		return
	}
	sort.Float64s(waits)
	s.Episodes, s.Hours = len(waits), math.Round(waits[len(waits)/2]*10)/10
	s.Fastest.Media = b.media("a", &fastest.Media, fastest.Private)
	b.doc.Simulcast = s
}

func (b *wrappedBuilder) movies(anime []*yearEntry) {
	m := &wMovies{Source: srcAniList}
	var list []*yearEntry
	mins := 0.0
	for _, y := range anime {
		if y.e.Media.Format != "MOVIE" || y.eps == 0 && !y.completed {
			continue
		}
		m.Count++
		mins += minutesPerEpisode(&y.e.Media)
		if b.showable(y) {
			list = append(list, y)
		}
	}
	if len(list) == 0 {
		return
	}
	m.Hours = math.Round(mins/6) / 10
	sort.SliceStable(list, func(i, j int) bool { return list[i].e.Score > list[j].e.Score })
	for _, y := range list[:min(4, len(list))] {
		m.Media = append(m.Media, b.use(y, "a"))
	}
	b.doc.Movies = m
}

// wrappedMaxCovers bounds the covers on "your year in covers".
const wrappedMaxCovers = 60

func (b *wrappedBuilder) covers(anime []*yearEntry) {
	list := b.ranked(anime)
	if len(list) < 6 {
		return
	}
	for _, y := range list[:min(wrappedMaxCovers, len(list))] {
		b.doc.Covers = append(b.doc.Covers, b.use(y, "a"))
	}
}

// sameVoice builds "who else has this voice?": two characters from different
// shows with the same Japanese voice actor, and two others as wrong answers.
func (b *wrappedBuilder) sameVoice(anime []*yearEntry) {
	type char struct {
		p   alPerson
		y   *yearEntry
		vas map[int]bool
	}
	type voiceTime struct {
		shows map[int]bool
		mins  float64
	}
	heard := map[int]*voiceTime{}
	var chars []char
	byVA := map[int][]int{}
	actors := map[int]alPerson{}
	seen := map[int]bool{}
	for _, y := range b.ranked(anime) {
		c := b.in.AniList.Credits[y.e.Media.ID]
		if c == nil {
			continue
		}
		for _, e := range c.Characters.Edges {
			for _, va := range e.VoiceActors {
				v := heard[va.ID]
				if v == nil {
					v = &voiceTime{shows: map[int]bool{}}
					heard[va.ID] = v
				}
				if !v.shows[y.e.Media.ID] {
					v.shows[y.e.Media.ID] = true
					v.mins += y.minutes
				}
			}
			// Main characters only: the ones you remember.
			if e.Role != "MAIN" || seen[e.Node.ID] || e.Node.Image.Large == "" || strings.Contains(e.Node.Image.Large, "default") || len(e.VoiceActors) == 0 {
				continue
			}
			seen[e.Node.ID] = true // a character of several seasons counts once
			ch := char{e.Node, y, map[int]bool{}}
			for _, va := range e.VoiceActors {
				ch.vas[va.ID] = true
				actors[va.ID] = va
				byVA[va.ID] = append(byVA[va.ID], len(chars))
			}
			chars = append(chars, ch)
		}
	}
	// The voice heard in the most shows that has two main characters to ask
	// about, in the order the "voice you heard most" page uses.
	vaIDs := make([]int, 0, len(byVA))
	for id := range byVA {
		vaIDs = append(vaIDs, id)
	}
	sort.Slice(vaIDs, func(i, j int) bool {
		a, c := heard[vaIDs[i]], heard[vaIDs[j]]
		if len(a.shows) != len(c.shows) {
			return len(a.shows) > len(c.shows)
		}
		if a.mins != c.mins {
			return a.mins > c.mins
		}
		return vaIDs[i] < vaIDs[j]
	})
	var clue, right char
	var wrong []char
	voice := 0
	for _, id := range vaIDs {
		// The pair from the shows you watched most.
		l, bestA, bestB, best := byVA[id], 0, 0, math.MaxInt
		for i := range l {
			for j := i + 1; j < len(l); j++ {
				a, c := chars[l[i]], chars[l[j]]
				if a.y == c.y || a.p.Name.Full == c.p.Name.Full || sameFranchise(&a.y.e.Media, &c.y.e.Media) {
					continue
				}
				if l[i]+l[j] < best {
					bestA, bestB, best = l[i], l[j], l[i]+l[j]
				}
			}
		}
		if best == math.MaxInt {
			continue
		}
		clue, right, wrong = chars[bestA], chars[bestB], nil
		// Wrong answers: same gender when AniList has it, so it isn't obvious.
		for _, strict := range []bool{true, false} {
			for _, c := range chars {
				if len(wrong) == 2 {
					break
				}
				if c.vas[id] || c.y == clue.y || c.y == right.y || strict && c.p.Gender != right.p.Gender {
					continue
				}
				dup := false
				for _, w := range wrong {
					dup = dup || w.p.ID == c.p.ID || w.y == c.y
				}
				if !dup {
					wrong = append(wrong, c)
				}
			}
		}
		if len(wrong) == 2 {
			voice = id
			break
		}
	}
	if voice == 0 {
		return
	}
	mk := func(c char) wCharacter {
		return wCharacter{Name: c.p.Name.Full, Image: b.image(fmt.Sprintf("c%d", c.p.ID), c.p.Image.Large), Media: b.use(c.y, "a")}
	}
	g := &wSameVoice{Actor: actors[voice].Name.Full, Image: b.personImage(actors[voice]), Clue: mk(clue),
		Options: []wCharacter{mk(right), mk(wrong[0]), mk(wrong[1])}}
	g.Answer = (b.in.Year + right.p.ID) % 3
	g.Options[0], g.Options[g.Answer] = g.Options[g.Answer], g.Options[0]
	g.Most = b.doc.People != nil && b.doc.People.VoiceActor != nil && b.doc.People.VoiceActor.Name == g.Actor
	b.doc.Games.SameVoice = g
}

// sameFranchise reports whether two titles look like seasons of one show.
func sameFranchise(a, c *alMedia) bool {
	for _, p := range [][2]string{{a.Title.Romaji, c.Title.Romaji}, {a.Title.English, c.Title.English}} {
		x, y := strings.Fields(nonAlnum.ReplaceAllString(strings.ToLower(p[0]), " ")), strings.Fields(nonAlnum.ReplaceAllString(strings.ToLower(p[1]), " "))
		if len(x) == 0 || len(y) == 0 {
			continue
		}
		same := 0
		for same < min(len(x), len(y)) && x[same] == y[same] {
			same++
		}
		if same >= 2 || same == 1 && (len(x) == 1 || len(y) == 1 || len(x[0]) >= 6) {
			return true
		}
	}
	return false
}

// ---------------------------------------------------------------------------
// Koushin's own pages
// ---------------------------------------------------------------------------

func minutes(sec float64) int { return int(math.Round(sec / 60)) }

// moment turns a statistics episode into a page's, or nil when the show may
// not be named.
func (b *wrappedBuilder) moment(e *stats.YearEpisode) *wMoment {
	if e == nil {
		return nil
	}
	key := b.koushinMedia(stats.YearAnime{AniID: e.AniID, Title: e.Title})
	if b.koushinHidden(key) {
		return nil
	}
	t := e.Local()
	return &wMoment{Media: key, Episode: e.Episode, Date: t.Format("2006-01-02"), Time: t.Format("15:04"), Count: e.Count}
}

// firstMoment returns the first episode of a list that may be named.
func (b *wrappedBuilder) firstMoment(l []stats.YearEpisode) (*wMoment, *stats.YearEpisode) {
	for i := range l {
		if m := b.moment(&l[i]); m != nil {
			return m, &l[i]
		}
	}
	return nil, nil
}

// shownAnime returns the shows of a list that may be named.
func (b *wrappedBuilder) shownAnime(l []stats.YearAnime, most int) (keys []string, shows []stats.YearAnime) {
	for _, a := range l {
		if key := b.koushinMedia(a); len(keys) < most && !b.koushinHidden(key) {
			keys, shows = append(keys, key), append(shows, a)
		}
	}
	return
}

func (b *wrappedBuilder) habits(k *wKoushin) {
	ky := b.in.Koushin
	h := &ky.Habits
	if h.DetailSince > 0 {
		k.DetailSince = time.UnixMilli(h.DetailSince).In(time.FixedZone("", h.DetailSinceTZ*60)).Format("2006-01-02")
	}

	if ky.PlaySec >= 3*3600 {
		w := &wWhen{Latest: b.moment(h.LatestNight)}
		for d, sec := range ky.Weekdays {
			if sec > ky.Weekdays[w.Weekday] {
				w.Weekday = d
			}
		}
		w.WeekdayShare = round3(ky.Weekdays[w.Weekday] / ky.PlaySec)
		k.When = w
	}

	if h.MostInSitting >= stats.MarathonEps || h.StreakDays >= 3 {
		k.Binges = &wBinges{Marathons: ky.Marathons, Most: h.MostInSitting, Day: h.BiggestDay, DayEps: h.BiggestDayCount,
			Streak: h.StreakDays, StreakFrom: h.StreakFrom}
	}

	if h.SpedUp > 0 && h.SavedSec >= 30 {
		k.Speed = &wSpeed{Episodes: h.SpedUp, SavedMin: max(1, minutes(h.SavedSec))}
		if m := b.moment(h.Fastest); m != nil {
			m.Speed = h.Fastest.Value
			k.Speed.Fastest = m
		}
	}

	if ky.Sessions >= 5 && h.Pauses+h.SeeksFwd+h.SeeksBack > 0 {
		k.Skips = &wSkips{Pauses: h.Pauses, PausedMin: minutes(ky.PausedSec), SkippedMin: minutes(h.SeekFwdSec),
			RewoundMin: minutes(h.SeekBackSec), Rewinds: h.SeeksBack}
	}

	if m, e := b.firstMoment(h.Rewound); m != nil {
		m.Position = int(e.Value)
		k.Rewound = m
	}
	k.Rewatched, _ = b.firstMoment(h.Rewatched)

	b.openings(k)

	if ky.Parties > 0 && ky.PartySec >= 60 {
		p := &wParty{Parties: ky.Parties, Hours: math.Round(ky.PartySec/360) / 10, Hosted: h.Hosted, Peak: h.PartyPeak, People: len(ky.People)}
		if len(ky.People) > 0 && ky.People[0].Name != "" {
			p.With, p.WithHrs, p.WithEps = ky.People[0].Name, math.Round(ky.People[0].PlaySec/360)/10, ky.People[0].Completed
		}
		p.Media, _ = b.shownAnime(h.PartyShows, 3)
		k.Party = p
	}

	if ky.Completed >= 5 {
		s := &wSetup{}
		if known := h.AudioJaSec + h.AudioOther; known >= 600 {
			s.HasAudio, s.Japanese = true, round3(h.AudioJaSec/known)
		}
		if len(h.Resolutions) > 0 {
			s.Resolution, s.ResEps = h.Resolutions[0].Name, h.Resolutions[0].Count
		}
		if s.HasAudio || s.Resolution != "" {
			k.Setup = s
		}
	}

	if h.Filler > 0 {
		k.Filler = &wFiller{Episodes: h.Filler}
		if keys, shows := b.shownAnime(h.FillerShows, 1); len(keys) > 0 {
			k.Filler.Media, k.Filler.ShowEps = keys[0], shows[0].Completed
		}
	}

	if ky.AppSec >= 3600 {
		k.App = &wApp{Hours: math.Round(ky.AppSec/360) / 10, Launches: ky.Launches, Syncs: h.Syncs, Crashes: ky.Crashes, Updates: h.Updates}
	}
}

// openings says how often openings were skipped, from the episodes where
// Koushin could tell.
func (b *wrappedBuilder) openings(k *wKoushin) {
	o := &wOpenings{}
	var never *stats.ThemeCount
	for i := range b.in.Koushin.Themes {
		t := &b.in.Koushin.Themes[i]
		if t.Theme.Type != "OP" {
			continue
		}
		o.Watched += t.Watched
		o.Skipped += t.Skipped
		o.Total += t.Episodes
		if t.Watched >= 3 && t.Skipped == 0 && t.Theme.Song != "" && (never == nil || t.Watched > never.Watched) &&
			!b.koushinHidden(b.koushinMedia(stats.YearAnime{AniID: t.AniID, Title: t.Title})) {
			never = t
		}
	}
	if o.Watched+o.Skipped < 10 {
		return
	}
	if never != nil {
		o.Never = &wTheme{Source: srcAnimeThemes + "+" + srcKoushin, Type: never.Theme.Type, Slug: never.Theme.Slug, Song: never.Theme.Song,
			Artist: never.Theme.Artist, Media: b.koushinMedia(stats.YearAnime{AniID: never.AniID, Title: never.Title}), Episodes: never.Watched}
	}
	k.Openings = o
}
