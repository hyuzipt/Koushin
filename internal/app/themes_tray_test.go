package app

import (
	"strings"
	"testing"

	"koushin/internal/anime"
)

func TestFitThemesAndMenuText(t *testing.T) {
	many := make([]anime.EpisodeTheme, 6)
	for i := range many {
		many[i].Slug = "OP"
	}
	if got := fitThemes(many); got != nil {
		t.Fatalf("too many unplaced candidates must show nothing: %v", got)
	}
	many[0].Exact, many[1].Exact = true, true
	if got := fitThemes(many); len(got) != 2 {
		t.Fatalf("placed ones should be kept: %v", got)
	}
	if got := menuText("OP: Rock & Roll - A & B"); got != "OP: Rock && Roll - A && B" {
		t.Fatalf("menuText: %q", got)
	}
	if got := []rune(menuText(strings.Repeat("x", 200))); len(got) != 70 {
		t.Fatalf("menuText length %d", len(got))
	}
}
