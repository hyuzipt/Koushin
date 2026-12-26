package wrapped

import (
	"context"
	"os"
	"testing"
	"time"
)

// TestWrappedLiveQueries sends every Wrapped query once to AniList's public
// API (a public profile and a public show; no account). Opt-in only:
// KOUSHIN_LIVE_ANILIST=1.
func TestWrappedLiveQueries(t *testing.T) {
	if os.Getenv("KOUSHIN_LIVE_ANILIST") == "" {
		t.Skip("set KOUSHIN_LIVE_ANILIST=1 to query AniList")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	defer cancel()
	p := newALPacer("koushin-wrapped-test")
	var users struct {
		Page struct {
			Users []struct {
				ID   int    `json:"id"`
				Name string `json:"name"`
			} `json:"users"`
		} `json:"Page"`
	}
	if err := p.gql(ctx, "", `query { Page(perPage: 5) { users(search: "anime") { id name } } }`, nil, &users); err != nil || len(users.Page.Users) == 0 {
		t.Fatalf("find a public user: %v", err)
	}
	var anime []alEntry
	u := users.Page.Users[0]
	for _, cand := range users.Page.Users {
		list, err := p.fetchCollection(ctx, "", cand.ID, "ANIME")
		if err != nil {
			t.Fatalf("anime list: %v", err)
		}
		if len(list) > 0 {
			u, anime = cand, list
			break
		}
	}
	if len(anime) == 0 {
		t.Skip("no public list among the users found")
	}
	v, err := p.fetchViewer(ctx, "", u.Name)
	if err != nil || v.ID != u.ID {
		t.Fatalf("user: %v %+v", err, v.ID)
	}
	if v.MediaListOptions.ScoreFormat == "" {
		t.Error("no score format")
	}
	// Every format comes back converted, in its own range.
	for _, e := range anime {
		if e.Score <= 0 {
			continue
		}
		if e.Score5 < 1 || e.Score5 > 5 || e.Score10 < 1 || e.Score10 > 10 || e.Score10D <= 0 || e.Score10D > 10 || e.Score3 < 1 || e.Score3 > 3 {
			t.Errorf("score %v converted to 10d %v, 10 %v, 5 %v, 3 %v", e.Score, e.Score10D, e.Score10, e.Score5, e.Score3)
		}
		t.Logf("score format %s: %v = %v / %v / %v★ / %v", v.MediaListOptions.ScoreFormat, e.Score, e.Score10D, e.Score10, e.Score5, e.Score3)
		break
	}
	// The signed-in query's extra fields (options), checked on a public user.
	if err := p.gql(ctx, "", `query($n: String) { User(name: $n) { options { displayAdultContent disabledListActivity { type disabled } } } }`, map[string]any{"n": u.Name}, nil); err != nil {
		t.Fatalf("viewer options: %v", err)
	}
	if _, err := p.fetchCollection(ctx, "", u.ID, "MANGA"); err != nil {
		t.Fatalf("manga list: %v", err)
	}
	now := time.Now()
	acts, err := p.fetchActivities(ctx, "", u.ID, now.AddDate(0, -1, 0).Unix(), now.Unix())
	if err != nil {
		t.Fatalf("activities: %v", err)
	}
	cr, err := p.fetchCredits(ctx, "", []int{1, 21})
	if err != nil || cr[1] == nil || len(cr[1].Characters.Edges) == 0 {
		t.Fatalf("credits: %v", err)
	}
	pub, err := p.fetchPublicMedia(ctx, []int{1, 21})
	if err != nil || pub[1] == nil || pub[1].title() == "" {
		t.Fatalf("public media: %v", err)
	}
	staff := 0
	for _, e := range cr[1].Staff.Edges {
		if e.Node.Name.Full != "" {
			staff++
		}
	}
	t.Logf("ok: %d entries, %d activities in the last month, %d staff on show 1, %q, %d requests, limit %d/min",
		len(anime), len(acts), staff, pub[1].title(), p.count, p.limit)
}
