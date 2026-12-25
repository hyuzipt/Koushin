package main

import (
	"bytes"
	"embed"
	"encoding/base64"
)

// The small pages Koushin opens in the browser: the anime selector, joining a
// watch party and the AniList login.
//
//go:embed web/pages.css web/blob.webp web/selector.html web/party.html web/login.html
var pagesFS embed.FS

// localPage returns a page of web/ with the shared look (web/pages.css and its
// chrome image) inside it. The servers behind these pages stop soon after use,
// so a page has to be one complete response.
func localPage(name string) []byte {
	page, _ := pagesFS.ReadFile("web/" + name)
	css, _ := pagesFS.ReadFile("web/pages.css")
	blob, _ := pagesFS.ReadFile("web/blob.webp")
	css = bytes.Replace(css, []byte("__BLOB__"), []byte("data:image/webp;base64,"+base64.StdEncoding.EncodeToString(blob)), 1)
	return bytes.Replace(page, []byte("/*pages.css*/"), css, 1)
}
