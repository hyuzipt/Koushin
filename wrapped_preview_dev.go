//go:build !release

package main

// wrapped_preview_dev.go: preview data for Koushin Wrapped (development
// builds only). Development builds have statistics off, so the page is
// developed against fixtures:
//
//	koushin --wrapped-preview anilist-2026     signed in, AniList-heavy 2026
//	koushin --wrapped-preview no-anilist-2026  not signed in: Koushin only
//	koushin --wrapped-preview almost-empty-2026
//	koushin --wrapped-preview rich-2027        a full year of both
//	koushin --wrapped-preview @someone         a public AniList list, live
//	koushin --wrapped-preview file.json        a saved data model
//
// Fixtures use made-up shows and people, and no images (the page draws its
// typographic covers). They come from synthetic inputs run through the real
// builder, so they always match the model.

import (
	"bytes"
	"context"
	"encoding/binary"
	"encoding/json"
	"fmt"
	"image"
	"image/color"
	"image/gif"
	"image/png"
	"math"
	"math/rand"
	"os"
	"sort"
	"strings"
	"time"

	"koushin/internal/stats"
)

func wrappedPreviewBundle(name string) (*wrappedBundle, error) {
	switch {
	case strings.HasPrefix(name, "@"):
		return wrappedPreviewLive(strings.TrimPrefix(name, "@"))
	case strings.HasSuffix(strings.ToLower(name), ".json"):
		data, err := os.ReadFile(name)
		if err != nil {
			return nil, err
		}
		var b wrappedBundle
		if json.Unmarshal(data, &b) == nil && len(b.Doc) > 0 {
			return &b, nil
		}
		return &wrappedBundle{Doc: data, Images: map[string]*wrappedImage{}}, nil
	}
	in, ok := wrappedFixture(name)
	if !ok {
		return nil, fmt.Errorf("unknown preview %q (try anilist-2026, no-anilist-2026, almost-empty-2026, rich-2027, @user or a .json file)", name)
	}
	doc, refs := buildWrapped(in)
	images := map[string]*wrappedImage{}
	for i, r := range refs {
		images[r.Key] = previewPortrait(i)
	}
	if doc.User != nil {
		// A drawn stand-in for the AniList profile picture, so the share
		// card can be checked with and without one.
		doc.User.Avatar = "u-preview"
		images[doc.User.Avatar] = previewAvatar()
	}
	data, err := json.Marshal(doc)
	if err != nil {
		return nil, err
	}
	b := &wrappedBundle{Doc: data, Images: images}
	if in.Opening != nil && in.Opening.Audio != "" {
		b.Audio = previewTune()
	}
	return b, nil
}

// previewPortrait draws a stand-in for a person's or character's photo.
func previewPortrait(i int) *wrappedImage {
	const w, h = 160, 220
	img := image.NewRGBA(image.Rect(0, 0, w, h))
	bg := color.RGBA{uint8(60 + i*47%140), uint8(60 + i*83%140), uint8(90 + i*29%140), 255}
	for y := 0; y < h; y++ {
		for x := 0; x < w; x++ {
			c := bg
			dx, dy := float64(x-w/2), float64(y-h*2/5)
			if dx*dx+dy*dy < 40*40 || y > h*2/3 && dx*dx/3 < float64((y-h*2/3)*60) {
				c = color.RGBA{240, 232, 226, 255}
			}
			img.SetRGBA(x, y, c)
		}
	}
	var buf bytes.Buffer
	_ = png.Encode(&buf, img)
	return &wrappedImage{Type: "image/png", Data: buf.Bytes()}
}

// previewTune is a stand-in for an opening: 20 seconds of quiet arpeggio.
func previewTune() *wrappedImage {
	const rate, secs = 22050, 20
	n := rate * secs
	buf := bytes.NewBuffer(make([]byte, 0, 44+2*n))
	buf.WriteString("RIFF")
	_ = binary.Write(buf, binary.LittleEndian, uint32(36+2*n))
	buf.WriteString("WAVEfmt ")
	_ = binary.Write(buf, binary.LittleEndian, uint32(16))
	for _, v := range []any{uint16(1), uint16(1), uint32(rate), uint32(2 * rate), uint16(2), uint16(16)} {
		_ = binary.Write(buf, binary.LittleEndian, v)
	}
	buf.WriteString("data")
	_ = binary.Write(buf, binary.LittleEndian, uint32(2*n))
	notes := []float64{261.6, 329.6, 392, 523.3, 392, 329.6}
	for i := 0; i < n; i++ {
		t := float64(i) / rate
		k := int(t * 4)
		env := math.Exp(-3 * (t*4 - float64(k)))
		_ = binary.Write(buf, binary.LittleEndian, int16(6000*env*math.Sin(2*math.Pi*notes[k%len(notes)]*t)))
	}
	return &wrappedImage{Type: "audio/wav", Data: buf.Bytes()}
}

// previewAvatar draws an animated stand-in: a dot circling a face, 24
// frames of 60 ms, then a 600 ms pause, like real animated avatars that
// hold a frame.
func previewAvatar() *wrappedImage {
	const n, frames = 230, 24
	pal := color.Palette{color.RGBA{0, 0, 0, 255}}
	for i := 1; i < 255; i++ {
		t := float64(i) / 255
		pal = append(pal, color.RGBA{uint8(90 + 120*t), uint8(70 + 60*(1-t)), uint8(200 - 80*t), 255})
	}
	pal = append(pal, color.RGBA{240, 236, 250, 255})
	anim := &gif.GIF{}
	for f := 0; f < frames; f++ {
		img := image.NewPaletted(image.Rect(0, 0, n, n), pal)
		a := 2 * math.Pi * float64(f) / frames
		ox, oy := float64(n)/2+70*math.Cos(a), float64(n)/2+70*math.Sin(a)
		for y := 0; y < n; y++ {
			for x := 0; x < n; x++ {
				idx := uint8(1 + (x+y)*253/(2*n))
				dx, dy := float64(x-n/2), float64(y-n*2/5)
				ex, ey := float64(x)-ox, float64(y)-oy
				if dx*dx+dy*dy < float64(n*n)/25 || (y > n*2/3 && dx*dx < float64(n*n)/9) || ex*ex+ey*ey < 300 {
					idx = 255
				}
				img.SetColorIndex(x, y, idx)
			}
		}
		delay := 6
		if f == frames-1 {
			delay = 60
		}
		anim.Image = append(anim.Image, img)
		anim.Delay = append(anim.Delay, delay)
	}
	var buf bytes.Buffer
	_ = gif.EncodeAll(&buf, anim)
	return &wrappedImage{Type: "image/gif", Data: buf.Bytes()}
}

// wrappedPreviewLive builds a Wrapped from a public AniList profile, with
// images, without saving anything.
func wrappedPreviewLive(user string) (*wrappedBundle, error) {
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Minute)
	defer cancel()
	now := time.Now()
	year, dates, ok := wrappedYearFor(now)
	if !ok {
		year, dates = now.Year(), wrappedDatesFor(now.Year())
	}
	ua := loadConfig().UserAgent
	p := newALPacer(ua)
	al, err := fetchWrappedAniList(ctx, p, "", 0, user, year, dates, now.Location())
	if err != nil {
		return nil, err
	}
	in := wrappedInputs{Year: year, Dates: dates, Now: now, AniList: al}
	if err := fetchWrappedExtras(ctx, p, "", &in); err != nil {
		return nil, err
	}
	logAppend(fmt.Sprintf("wrapped preview: %d AniList requests", p.count))
	dir, err := os.MkdirTemp("", "koushin-wrapped-preview")
	if err != nil {
		return nil, err
	}
	defer os.RemoveAll(dir)
	wrappedOpeningWait = 0
	if err := prepareWrappedOpening(ctx, dir, &in, ua); err != nil {
		return nil, err
	}
	b, err := wrappedAssemble(ctx, in, ua)
	if err == nil {
		b.Audio = loadOpeningAudio(dir, year)
	}
	return b, err
}

// wrappedFixture returns the synthetic inputs of a named fixture.
func wrappedFixture(name string) (wrappedInputs, bool) {
	switch name {
	case "anilist-2026":
		return fixtureYear(2026, 1, true, true, 0.25), true
	case "no-anilist-2026":
		return fixtureYear(2026, 2, false, true, 0.35), true
	case "almost-empty-2026":
		in := fixtureYear(2026, 3, false, true, 0.01)
		return in, true
	case "rich-2027":
		return fixtureYear(2027, 4, true, true, 1), true
	}
	return wrappedInputs{}, false
}

var fixtureTitles = []string{
	"Lanterns Over Kessel Bay", "Orbit Café", "The Ninth Rook", "Paper Moon Courier", "Hikari Engine",
	"Saltwind Academy", "Clockwork Hearts", "Rainy Day Detective Club", "Starlit Kitchen", "Glass Garden",
	"The Long Summer of Mio", "Neon Shrine", "Ashfall Knights", "Bluebird Station", "Mirror Lake",
	"Tsukimi Street", "Ghost Signal", "Velvet Arcade", "Second Spring", "The Quiet Forge",
	"Polar Express Line", "Ribbon & Steel", "Moth Lantern", "Seven Bells", "Hollow Crown",
	"Little Comet", "Sunday Wizards", "Iron Petal", "Dreamline", "Kite Weather",
	"Copper Valley", "Night Market Diaries", "Cloud Tailor", "Silent Orchestra", "Fox Lantern Inn",
	"Wavelength", "The Last Ferry", "Honey & Thunder", "Paper Tigers", "Echo Harbor",
}

var fixtureGenres = []string{"Action", "Comedy", "Drama", "Fantasy", "Romance", "Slice of Life", "Sci-Fi", "Mystery", "Sports", "Music"}

// fixtureYear makes a believable year. scale shrinks the Koushin part
// (tracking started late in the year); seed varies the shows.
func fixtureYear(year int, seed int64, signedIn, withKoushin bool, scale float64) wrappedInputs {
	r := rand.New(rand.NewSource(seed))
	loc := time.FixedZone("WET", 0)
	dates := wrappedDatesFor(year)
	now := dates.Cutoff.at(loc).Add(10 * time.Hour)
	in := wrappedInputs{Year: year, Dates: dates, Now: now, Public: map[int]*alMedia{}}

	media := make([]alMedia, len(fixtureTitles))
	seasons := []string{"WINTER", "SPRING", "SUMMER", "FALL"}
	for i, t := range fixtureTitles {
		m := &media[i]
		m.ID = 900000 + i
		m.Title.English = t
		m.CoverImage.Color = fmt.Sprintf("#%02x%02x%02x", 60+r.Intn(180), 60+r.Intn(180), 60+r.Intn(180))
		m.Format = "TV"
		m.Episodes = []int{12, 12, 13, 24, 25, 11}[r.Intn(6)]
		m.Duration = 24
		if i%13 == 7 {
			m.Format, m.Episodes, m.Duration = "MOVIE", 1, 105
		}
		y := year
		if i%3 == 2 {
			y = year - 1 - r.Intn(20)
		}
		m.SeasonYear, m.StartDate.Year = y, y
		m.Season = seasons[r.Intn(4)]
		if i%4 == 0 && y == year {
			m.Season = "FALL"
		}
		m.Genres = []string{fixtureGenres[r.Intn(len(fixtureGenres))], fixtureGenres[r.Intn(len(fixtureGenres))]}
		if m.Genres[0] == m.Genres[1] {
			m.Genres = m.Genres[:1]
		}
		if i%2 == 0 {
			m.Genres = append(m.Genres, "Fantasy")
		}
		m.Popularity = 3000 + r.Intn(300000)
		m.MeanScore = 60 + r.Intn(30)
		studio := []string{"Studio Hoshizora", "Kumo Animation", "Atelier Ren", "Studio Hoshizora"}[r.Intn(4)]
		m.Studios.Edges = append(m.Studios.Edges, struct {
			IsMain bool `json:"isMain"`
			Node   struct {
				ID                int    `json:"id"`
				Name              string `json:"name"`
				IsAnimationStudio bool   `json:"isAnimationStudio"`
			} `json:"node"`
		}{IsMain: true})
		e := &m.Studios.Edges[0]
		e.Node.ID, e.Node.Name, e.Node.IsAnimationStudio = len(studio), studio, true
	}

	if signedIn {
		al := &alData{Credits: map[int]*alCredits{}, Details: map[int]*alDetails{}, Airing: map[int]map[int]int64{}}
		al.Viewer.ID, al.Viewer.Name = 4242, "preview"
		// The two signed-in fixtures use different score formats.
		al.Viewer.MediaListOptions.ScoreFormat = map[int]string{2026: "POINT_5", 2027: "POINT_10_DECIMAL"}[year]
		al.Viewer.Statistics.Anime.MinutesWatched = 90000
		al.Viewer.Statistics.Anime.StartYears = []alStartYear{{StartYear: year, Count: 34, MinutesWatched: 9200}}
		al.Viewer.Statistics.Manga.StartYears = []alStartYear{{StartYear: year, ChaptersRead: 360}}
		for i, g := range fixtureGenres {
			al.Viewer.Statistics.Anime.Genres = append(al.Viewer.Statistics.Anime.Genres, struct {
				Genre          string `json:"genre"`
				Count          int    `json:"count"`
				MinutesWatched int    `json:"minutesWatched"`
			}{g, 40 - 3*i, 90000 / (i + 3)})
		}
		actID := 1
		jan1 := time.Date(year, 1, 1, 0, 0, 0, 0, loc)
		days := int(dates.Cutoff.at(loc).Sub(jan1).Hours()/24) - 1
		for i := range media {
			m := media[i]
			e := alEntry{ID: i + 1, Media: m, CreatedAt: jan1.AddDate(-1, 0, 0).Unix()}
			if i >= 34 {
				e.Status = aniStatusPlanning
				if i%2 == 0 {
					e.CreatedAt = jan1.AddDate(0, 5, i).Unix()
				}
				al.Anime = append(al.Anime, e)
				continue
			}
			start := jan1.AddDate(0, 0, r.Intn(days-20)).Add(time.Duration(18+r.Intn(6)) * time.Hour)
			sy, sm, sd := start.Date()
			smi := int(sm)
			e.StartedAt = alFuzzy{&sy, &smi, &sd}
			watch := m.Episodes
			switch {
			case i%9 == 4:
				watch = 1 + r.Intn(3)
				e.Status = aniStatusDropped
			case i%7 == 3:
				watch = m.Episodes / 2
				e.Status = aniStatusCurrent
			default:
				e.Status = aniStatusCompleted
			}
			e.Progress = watch
			if e.Status == aniStatusCompleted || i%5 == 0 {
				e.Score = float64(max(10, min(100, m.MeanScore+r.Intn(41)-20)))
				if i == 6 {
					e.Score = 35 // a hot take
				}
				if i == 11 || i == 17 {
					e.Score = 98 // a tie at the top
				}
			}
			// Activities: a few episodes at a time, mostly in the evening.
			t, ep := start, 0
			for ep < watch {
				n := min(watch-ep, 1+r.Intn(4))
				if i == 0 && ep == 0 {
					n = min(watch, 9) // a binge
				}
				prog := fmt.Sprintf("%d", ep+1)
				if n > 1 {
					prog = fmt.Sprintf("%d - %d", ep+1, ep+n)
				}
				if i%5 == 1 && m.SeasonYear == year { // watched a few hours after airing
					if al.Airing[m.ID] == nil {
						al.Airing[m.ID] = map[int]int64{}
					}
					al.Airing[m.ID][ep+n] = t.Add(-time.Duration(40+r.Intn(1800)) * time.Minute).Unix()
				}
				al.Activities = append(al.Activities, alActivity{ID: actID, Type: "ANIME_LIST", Status: "watched episode", Progress: &prog, CreatedAt: t.Unix()})
				al.Activities[len(al.Activities)-1].Media.ID = m.ID
				actID++
				ep += n
				t = t.AddDate(0, 0, 1+r.Intn(4))
				t = time.Date(t.Year(), t.Month(), t.Day(), []int{21, 22, 23, 0, 20, 23}[r.Intn(6)], r.Intn(60), 0, 0, loc)
				if !dates.window(year).Contains(t) {
					break
				}
			}
			switch e.Status {
			case aniStatusCompleted:
				cy, cm, cd := t.Date()
				cmi := int(cm)
				if dates.window(year).Contains(t) {
					e.CompletedAt = alFuzzy{&cy, &cmi, &cd}
					al.Activities = append(al.Activities, alActivity{ID: actID, Type: "ANIME_LIST", Status: "completed", CreatedAt: t.Unix()})
					al.Activities[len(al.Activities)-1].Media.ID = m.ID
					actID++
				} else {
					e.Status = aniStatusCurrent
				}
			case aniStatusDropped:
				al.Activities = append(al.Activities, alActivity{ID: actID, Type: "ANIME_LIST", Status: "dropped", CreatedAt: t.Unix()})
				al.Activities[len(al.Activities)-1].Media.ID = m.ID
				actID++
			}
			e.UpdatedAt = t.Unix()
			al.Anime = append(al.Anime, e)

			// Credits: one voice actor shows up in several shows.
			c := &alCredits{ID: m.ID}
			va := alPerson{ID: 7000 + r.Intn(40), Name: alName{fmt.Sprintf("Voice Actor %d", r.Intn(40))}}
			if i%3 == 0 {
				va = alPerson{ID: 7777, Name: alName{"Aoi Sakuraba"}}
			}
			c.Characters.Edges = append(c.Characters.Edges, struct {
				Role        string     `json:"role"`
				Node        alPerson   `json:"node"`
				VoiceActors []alPerson `json:"voiceActors"`
			}{Role: "MAIN", Node: alPerson{ID: 50000 + i, Gender: []string{"Female", "Male"}[i%2], Name: alName{fixtureCharacter(i)}, Image: alImage{"https://s4.anilist.co/preview.png"}}, VoiceActors: []alPerson{va}})
			for _, s := range []struct {
				role string
				p    alPerson
			}{
				{"Director", alPerson{ID: 7800 + i%4, Name: alName{[]string{"Jun Takamine", "Emi Sorano", "Kaoru Hibiki", "Shun Aizawa"}[i%4]}, Image: alImage{"https://s4.anilist.co/preview.png"}}},
				{"Episode Director (eps 3, 7)", alPerson{ID: 7850, Name: alName{"Not The Director"}}},
				{"Music", alPerson{ID: 7900 + i%5, Name: alName{[]string{"Rei Orihara", "Toru Minagawa", "Yui Asakura", "Ko Senda", "Hana Ito"}[i%5]}}},
			} {
				c.Staff.Edges = append(c.Staff.Edges, struct {
					Role string   `json:"role"`
					Node alPerson `json:"node"`
				}{s.role, s.p})
			}
			al.Credits[m.ID] = c
			al.Details[m.ID] = fixtureDetails(m.ID, i)
		}
		// Manga.
		for i := 0; i < 6; i++ {
			m := alMedia{ID: 800000 + i, Format: "MANGA", Chapters: 40 + 30*i, Genres: []string{fixtureGenres[i]}}
			m.Title.English = []string{"Ink & Iron", "The Bookbinder's Daughter", "Midnight Bento", "Sky Pirates of Oru", "Stray Cat Theory", "Winter Letters"}[i]
			m.Genres = append(m.Genres, []string{"Drama", "Fantasy", "Slice of Life"}[i%3])
			e := alEntry{ID: 1000 + i, Media: m, Status: aniStatusCurrent, Progress: 10 + 20*i, Score: float64([]int{88, 72, 95, 72, 80, 64}[i]), CreatedAt: jan1.AddDate(-1, 0, 0).Unix()}
			sy, sm := year, 1+i
			sd := 2
			e.StartedAt = alFuzzy{&sy, &sm, &sd}
			if i%2 == 0 {
				e.Status = aniStatusCompleted
				cy, cm, cd := year, 7+i/2, 20
				e.CompletedAt = alFuzzy{&cy, &cm, &cd}
			}
			t := jan1.AddDate(0, 1+i, 3)
			for ch := 0; ch < 10+20*i; ch += 10 {
				prog := fmt.Sprintf("%d - %d", ch+1, ch+10)
				al.Activities = append(al.Activities, alActivity{ID: actID, Type: "MANGA_LIST", Status: "read chapter", Progress: &prog, CreatedAt: t.Unix()})
				al.Activities[len(al.Activities)-1].Media.ID = m.ID
				actID++
				t = t.AddDate(0, 0, 3)
			}
			al.Manga = append(al.Manga, e)
		}
		in.AniList = al
	}

	if withKoushin {
		ky := &stats.KoushinYear{Days: map[string]float64{}}
		jan1 := time.Date(year, 1, 1, 0, 0, 0, 0, loc)
		since := jan1.AddDate(0, int(11-11*scale), 0)
		if scale < 0.05 {
			since = dates.Cutoff.at(loc).AddDate(0, 0, -3)
		}
		ky.FirstEvent, ky.Launches = since.UnixMilli(), int(40*scale)+1
		nShows := max(1, int(14*scale))
		for i := 0; i < nShows; i++ {
			m := media[(i*5+int(seed))%len(media)]
			eps := max(1, int(float64(12-i/2)*scale*3))
			if scale < 0.05 {
				eps = 1
			}
			eps = min(eps, max(1, m.Episodes))
			a := stats.YearAnime{Key: fmt.Sprintf("ani:%d", m.ID), AniID: m.ID, Title: m.Title.English,
				PlaySec: float64(eps) * 1380, Sessions: eps, Completed: eps, UniqueEps: eps}
			ky.Anime = append(ky.Anime, a)
			ky.PlaySec += a.PlaySec
			ky.Sessions += a.Sessions
			ky.Completed += a.Completed
			if !signedIn {
				mm := m
				in.Public[m.ID] = &mm
			}
		}
		sort.Slice(ky.Anime, func(i, j int) bool { return ky.Anime[i].PlaySec > ky.Anime[j].PlaySec })
		// Spread the time over evenings (mostly late) and some days.
		share := map[int]float64{19: .06, 20: .1, 21: .14, 22: .2, 23: .22, 0: .15, 1: .08, 14: .05}
		for h, s := range share {
			ky.Hours[h] = s * ky.PlaySec
		}
		for d := 0; d < 7; d++ {
			ky.Weekdays[d] = ky.PlaySec / 7
		}
		ky.Weekdays[6] *= 1.6
		nDays := max(1, int(110*scale))
		for d := 0; d < nDays; d++ {
			ky.Days[since.AddDate(0, 0, d*2%max(1, int(330*scale))).Format("2006-01-02")] += ky.PlaySec / float64(nDays)
		}
		if ky.Completed >= 3 {
			ky.LongestSitting = stats.YearSitting{Start: since.AddDate(0, 0, 9).Add(21 * time.Hour).UnixMilli(), Sec: 4 * 1440, Completed: 4}
			ky.Marathons = 1
		}
		if len(ky.Anime) > 0 && ky.Anime[0].UniqueEps >= 3 {
			a := ky.Anime[0]
			fixtureHabits(ky, since, scale)
			ky.Themes = []stats.ThemeCount{{Theme: stats.ThemeRef{ID: 1, Type: "OP", Slug: "OP1", Song: "Afterglow Parade", Artist: "Saya Minase"},
				AniID: a.AniID, Title: a.Title, Episodes: a.UniqueEps, Watched: a.UniqueEps - 1}}
			for i, o := range ky.Anime[1:] {
				t := stats.ThemeCount{Theme: stats.ThemeRef{ID: 2 + i, Type: "OP", Slug: "OP1", Song: "Second Verse", Artist: "The Lamplighters"},
					AniID: o.AniID, Title: o.Title, Episodes: o.UniqueEps, Watched: o.UniqueEps}
				if i > 0 {
					t.Theme.Song, t.Watched, t.Skipped = "Skipped Song", 1, o.UniqueEps-1
				}
				ky.Themes = append(ky.Themes, t)
			}
		}
		in.Koushin = ky
	}
	if in.Koushin != nil && len(in.Koushin.Themes) > 0 {
		t := in.Koushin.Themes[0]
		in.Opening = &wrappedOpening{AniID: t.AniID, Slug: t.Theme.Slug, Song: t.Theme.Song, Artist: t.Theme.Artist, Audio: "preview"}
	}
	return in
}

// fixtureDetails makes up a show's tags and list statistics.
func fixtureDetails(id, i int) *alDetails {
	var d alDetails
	tags := []string{"Found Family", "Time Travel", "Coming of Age", "Magic", "School", "Urban Fantasy", "Tragedy", "Food", "Detective", "Space", "Band", "Travel"}
	raw := []map[string]any{{"name": "The Ending Twist", "rank": 95, "category": "Theme-Other", "isMediaSpoiler": true}, {"name": "Male Protagonist", "rank": 95, "category": "Cast-Main Cast"}}
	for k := 0; k < 4; k++ {
		raw = append(raw, map[string]any{"name": tags[(i*(k+1)+k*k)%len(tags)], "rank": 60 + 8*k, "category": "Theme-Other"})
	}
	b, _ := json.Marshal(map[string]any{"id": id, "tags": raw, "stats": map[string]any{"statusDistribution": []map[string]any{
		{"status": "PLANNING", "amount": 90000}, {"status": "COMPLETED", "amount": 20000}, {"status": "CURRENT", "amount": 3000}, {"status": "DROPPED", "amount": 400 + i*37%19*300},
	}}})
	_ = json.Unmarshal(b, &d)
	return &d
}

// fixtureHabits fills the details behind Koushin's own pages.
func fixtureHabits(ky *stats.KoushinYear, since time.Time, scale float64) {
	n := func(v float64) int { return max(1, int(v*scale)) }
	ep := func(i int, h, m int) stats.YearEpisode {
		a := ky.Anime[i%len(ky.Anime)]
		return stats.YearEpisode{Key: a.Key, AniID: a.AniID, Title: a.Title, Episode: fmt.Sprint(i + 3),
			At: time.Date(since.Year(), since.Month(), since.Day()+6, h, m, 0, 0, since.Location()).UnixMilli()}
	}
	h := &ky.Habits
	h.DetailSince = since.AddDate(0, 0, 3).UnixMilli()
	late := ep(0, 4, 47)
	h.LatestNight = &late
	h.BiggestDay, h.BiggestDayCount, h.BiggestDaySec = since.AddDate(0, 0, 9).Format("2006-01-02"), 7, 9600
	h.StreakDays, h.StreakFrom, h.MostInSitting = 3+n(20), since.AddDate(0, 0, 2).Format("2006-01-02"), 4
	fastest := ep(1, 22, 5)
	fastest.Value = 1.75
	h.SpedUp, h.SavedSec, h.Fastest = n(60), 420*60*scale, &fastest
	h.Pauses, h.SeeksFwd, h.SeeksBack, h.SeekFwdSec, h.SeekBackSec = n(900), n(700), n(300), 50000*scale, 6200*scale
	ky.PausedSec = 40000 * scale
	back := ep(0, 23, 10)
	back.Value, back.Count = 1124, 4
	h.Rewound = []stats.YearEpisode{back}
	again := ep(1, 23, 10)
	again.Count = 3
	h.Rewatched = []stats.YearEpisode{again}
	h.Filler, h.FillerShows = 4, []stats.YearAnime{{Key: ky.Anime[0].Key, AniID: ky.Anime[0].AniID, Title: ky.Anime[0].Title, Completed: 3}}
	h.AudioJaSec, h.AudioOther = ky.PlaySec*.9, ky.PlaySec*.1
	h.Resolutions = []stats.NameCount{{Name: "1080p", Count: n(90)}}
	h.PartyShows, h.Hosted, h.Joined, h.PartyPeak = ky.Anime[:min(3, len(ky.Anime))], 2, 1, 4
	ky.Parties, ky.PartySec = 3, 9*3600*scale
	ky.People = []stats.YearPerson{{ID: 5, Name: "moonlit_otter", PlaySec: 7 * 3600 * scale, Completed: n(18)}, {ID: 6, Name: "second", PlaySec: 600}}
	h.Syncs, h.Updates, ky.AppSec, ky.Crashes = ky.Completed, 3, 900*3600*scale, 2
}

func fixtureCharacter(i int) string {
	first := []string{"Mio", "Ren", "Haru", "Yuki", "Sora", "Kai", "Noa", "Rin", "Aki", "Tomo"}
	last := []string{"Amano", "Kisaragi", "Hoshino", "Tachibana", "Mizuki", "Asahi", "Kurosawa"}
	return first[i%len(first)] + " " + last[i%len(last)]
}
