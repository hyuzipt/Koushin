package web

import (
	"bytes"
	"embed"
	"encoding/base64"
)

// The small pages Koushin opens in the browser: the anime selector, joining a
// watch party and the AniList login.
//
//go:embed pages.css blob.webp selector.html party.html login.html
var pagesFS embed.FS

// Page returns a page with the shared look (pages.css and its
// chrome image) inside it. The servers behind these pages stop soon after use,
// so a page has to be one complete response.
func Page(name string) []byte {
	page, _ := pagesFS.ReadFile(name)
	css, _ := pagesFS.ReadFile("pages.css")
	blob, _ := pagesFS.ReadFile("blob.webp")
	css = bytes.Replace(css, []byte("__BLOB__"), []byte("data:image/webp;base64,"+base64.StdEncoding.EncodeToString(blob)), 1)
	return bytes.Replace(page, []byte("/*pages.css*/"), css, 1)
}
