package app

import (
	"reflect"
	"testing"

	"koushin/internal/anime"
	"koushin/internal/wrapped"
)

func TestWrappedThemes(t *testing.T) {
	if got := wrappedThemes(nil); got != nil {
		t.Fatalf("no lookup gave %+v", got)
	}
	got := wrappedThemes(&anime.AnimeThemes{AniID: 1, Themes: []anime.Theme{
		{ID: 7, Type: "OP", Slug: "OP1", Group: true, Song: "S", Artist: "A", Entries: []anime.ThemeEntry{{}, {Audio: "first"}, {Audio: "second"}}},
		{ID: 8, Type: "ED", Slug: "ED1"},
	}})
	want := []wrapped.Theme{
		{ID: 7, Type: "OP", Slug: "OP1", Group: true, Song: "S", Artist: "A", Audio: "first"},
		{ID: 8, Type: "ED", Slug: "ED1"},
	}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("got %+v, want %+v", got, want)
	}
}
