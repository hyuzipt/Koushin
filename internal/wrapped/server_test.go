package wrapped

import (
	"net/http"
	"strings"
	"testing"
	"time"
)

// The page server stops soon after the newest page says it was closed, and
// ignores a close from a page that a reload already replaced.
func TestWrappedServerStopsWhenClosed(t *testing.T) {
	old := wrappedClosedGrace
	wrappedClosedGrace = 150 * time.Millisecond
	defer func() { wrappedClosedGrace = old }()

	stopped := make(chan struct{})
	s, err := wrappedServe(2026, &wrappedBundle{Doc: []byte(`{"year":2026}`), Images: map[string]*wrappedImage{}}, func() { close(stopped) })
	if err != nil {
		t.Fatal(err)
	}
	defer s.srv.Close()
	base, token, _ := strings.Cut(s.url, "/#t=")
	do := func(method, path, page, body string) int {
		req, _ := http.NewRequest(method, base+path, strings.NewReader(body))
		req.Header.Set("X-Koushin-Token", token)
		req.Header.Set("X-Koushin-Page", page)
		res, err := http.DefaultClient.Do(req)
		if err != nil {
			return 0
		}
		res.Body.Close()
		return res.StatusCode
	}

	// A reload: the new page loads, then the old page's "closed" arrives.
	if c := do("GET", "/api/data", "new", ""); c != 200 {
		t.Fatalf("data: %d", c)
	}
	do("POST", "/api/event", "old", `{"name":"closed"}`)
	select {
	case <-stopped:
		t.Fatal("stopped on the old page's close")
	case <-time.After(500 * time.Millisecond):
	}

	// A close with a wrong token is refused.
	if c := do("POST", "/api/event", "", `{"name":"closed","t":"nope","page":"new"}`); c != http.StatusForbidden {
		t.Errorf("bad token: %d", c)
	}
	// The newest page closes (a beacon: token and page in the body): the
	// server stops after the grace period.
	req, _ := http.NewRequest("POST", base+"/api/event", strings.NewReader(`{"name":"closed","t":"`+token+`","page":"new"}`))
	if res, err := http.DefaultClient.Do(req); err != nil || res.StatusCode != http.StatusNoContent {
		t.Fatalf("beacon: %v %v", err, res)
	} else {
		res.Body.Close()
	}
	select {
	case <-stopped:
	case <-time.After(3 * time.Second):
		t.Fatal("still running after the page closed")
	}
	if c := do("GET", "/api/data", "new", ""); c != 0 {
		t.Errorf("server still answers: %d", c)
	}
}
