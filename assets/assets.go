// Package assets holds the files built into Koushin.exe.
package assets

import _ "embed"

// Icon is Koushin's icon.
//
//go:embed koushin.ico
var Icon []byte
