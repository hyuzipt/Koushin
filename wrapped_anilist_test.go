package main

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"testing"
	"time"
)

// fakeAniList answers each request with the next reply of a script (then
// with ok), and a pacer whose waits are recorded instead of slept.
func fakeAniList(t *testing.T, reply func(n int, w http.ResponseWriter, vars map[string]any)) (*alPacer, *time.Duration) {
	t.Helper()
	n := 0
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var body struct {
			Variables map[string]any `json:"variables"`
		}
		_ = json.NewDecoder(r.Body).Decode(&body)
		n++
		reply(n, w, body.Variables)
	}))
	reset := func() {
		anilistLimit.mu.Lock()
		anilistLimit.until = time.Time{}
		anilistLimit.mu.Unlock()
	}
	reset()
	t.Cleanup(func() { srv.Close(); reset() })
	var waited time.Duration
	p := newALPacer("")
	p.url = srv.URL
	p.sleep = func(ctx context.Context, d time.Duration) error {
		if d > 0 {
			waited += d
			p.last = time.Time{}
			reset() // the wait is over
		}
		return ctx.Err()
	}
	return p, &waited
}

func tooMany(w http.ResponseWriter) {
	w.Header().Set("Retry-After", "20")
	w.WriteHeader(http.StatusTooManyRequests)
	fmt.Fprint(w, `{"data":null,"errors":[{"message":"Too Many Requests.","status":429}]}`)
}

// However often AniList says "too many requests", fetching goes on where it
// was: no page is asked for again once it arrived, and none is missing.
func TestWrappedWaitsOutRateLimit(t *testing.T) {
	pages := map[int]int{}
	p, waited := fakeAniList(t, func(n int, w http.ResponseWriter, vars map[string]any) {
		page := int(vars["p"].(float64))
		if page == 3 && n < 15 {
			tooMany(w)
			return
		}
		pages[page]++
		fmt.Fprintf(w, `{"data":{"Page":{"pageInfo":{"hasNextPage":%t},"activities":[{"id":%d,"createdAt":%d}]}}}`, page < 5, page, page)
	})
	before := p.interval()
	acts, err := p.fetchActivities(context.Background(), "", 1, 0, 100)
	if err != nil || len(acts) != 5 {
		t.Fatalf("%d activities, %v", len(acts), err)
	}
	for page := 1; page <= 5; page++ {
		if pages[page] != 1 {
			t.Errorf("page %d arrived %d times", page, pages[page])
		}
	}
	if p.count != 17 || *waited < 12*20*time.Second || p.interval() <= before {
		t.Errorf("%d requests, waited %s, pace %s", p.count, *waited, p.interval())
	}
}

func TestWrappedRetriesTemporaryProblems(t *testing.T) {
	var out struct{ OK bool }
	p, _ := fakeAniList(t, func(n int, w http.ResponseWriter, _ map[string]any) {
		switch n {
		case 1:
			w.WriteHeader(http.StatusBadGateway)
		case 2:
			w.WriteHeader(http.StatusForbidden)
			fmt.Fprint(w, `{"errors":[{"message":"The AniList API has been temporarily disabled","status":403}]}`)
		case 3:
			fmt.Fprint(w, "<html>")
		case 4: // the limit, inside a normal answer
			fmt.Fprint(w, `{"errors":[{"message":"Too Many Requests.","status":429}]}`)
		default:
			fmt.Fprint(w, `{"data":{"OK":true}}`)
		}
	})
	if err := p.gql(context.Background(), "", "{}", nil, &out); err != nil || !out.OK || p.count != 5 {
		t.Errorf("%+v after %d requests: %v", out, p.count, err)
	}

	// Down for good: an error in the end, so the attempt is made again later.
	p, _ = fakeAniList(t, func(_ int, w http.ResponseWriter, _ map[string]any) { w.WriteHeader(http.StatusBadGateway) })
	if err := p.gql(context.Background(), "", "{}", nil, nil); err == nil || p.count != len(alRetry)+1 {
		t.Errorf("%d requests, %v", p.count, err)
	}

	// A refusal isn't temporary.
	p, _ = fakeAniList(t, func(_ int, w http.ResponseWriter, _ map[string]any) {
		w.WriteHeader(http.StatusBadRequest)
		fmt.Fprint(w, `{"errors":[{"message":"Invalid token","status":400}]}`)
	})
	var refused errAniListGraphQL
	if err := p.gql(context.Background(), "", "{}", nil, nil); !errors.As(err, &refused) || p.count != 1 {
		t.Errorf("%d requests, %v", p.count, err)
	}
}

// Quitting Koushin ends the waiting.
func TestWrappedRateLimitStopsWithContext(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	p, _ := fakeAniList(t, func(n int, w http.ResponseWriter, _ map[string]any) {
		if n == 6 {
			cancel()
		}
		tooMany(w)
	})
	if err := p.gql(ctx, "", "{}", nil, nil); !errors.Is(err, context.Canceled) || p.count > 7 {
		t.Errorf("%d requests, %v", p.count, err)
	}
}
