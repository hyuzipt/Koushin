# systray (patched copy)

This is [github.com/getlantern/systray](https://github.com/getlantern/systray)
v1.2.2 (Apache License 2.0, see LICENSE), used through a `replace` in
Koushin's `go.mod`. The examples and tests of the original module are left out.

The only change: `AddSeparatorItem()` returns a separator bar as a `*MenuItem`,
so it can be hidden and shown like other items (`AddSeparator()` bars can't).
Koushin uses it under the tray's OP/ED entries, which are only visible while
something plays. Every change is marked with "Koushin patch":

* `systray.go`: the `isSeparator` field and `AddSeparatorItem`.
* `systray_windows.go`: `addOrUpdateMenuItem` (re)inserts a separator for it.
* `systray_nonwindows.go`: the same, without hiding support (unused by Koushin).

To compare with the original: `go mod download -json github.com/getlantern/systray@v1.2.2`
and diff its folder against this one.
