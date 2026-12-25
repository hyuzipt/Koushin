package main

import (
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

// Every local page is one complete response: the shared look is in it, it
// loads nothing else, and each element its script looks up exists.
func TestLocalPages(t *testing.T) {
	lookup := regexp.MustCompile(`(?:\$|getElementById)\('(\w+)'\)`)
	for _, name := range []string{"selector.html", "party.html", "login.html"} {
		page := string(localPage(name))
		if strings.Contains(page, "pages.css*/") || strings.Contains(page, "__BLOB__") {
			t.Errorf("%s: a placeholder wasn't filled in", name)
		}
		if !strings.Contains(page, ".panel::before") || !strings.Contains(page, "url(data:image/webp;base64,UklG") {
			t.Errorf("%s: the shared look is missing", name)
		}
		if strings.Contains(page, "<link") || strings.Contains(page, "<script src") {
			t.Errorf("%s: loads another file", name)
		}
		ids := lookup.FindAllStringSubmatch(page, -1)
		if len(ids) == 0 {
			t.Errorf("%s: no element lookups found", name)
		}
		for _, m := range ids {
			if n := strings.Count(page, ` id="`+m[1]+`"`); n != 1 {
				t.Errorf("%s: %d elements with id %q", name, n, m[1])
			}
		}
		// For looking at the pages without running Koushin.
		if dir := os.Getenv("KOUSHIN_PAGES_OUT"); dir != "" {
			if err := os.WriteFile(filepath.Join(dir, name), []byte(page), 0o600); err != nil {
				t.Error(err)
			}
		}
	}
}
