module koushin

go 1.23.0

require (
	github.com/5rahim/habari v0.1.7
	github.com/coder/websocket v1.8.14
	github.com/getlantern/systray v1.2.2
	github.com/natefinch/npipe v0.0.0-20160621034901-c1b8fa8bdcce
	golang.org/x/sys v0.1.0
)

require (
	github.com/getlantern/context v0.0.0-20190109183933-c447772a6520 // indirect
	github.com/getlantern/errors v0.0.0-20190325191628-abdb3e3e36f7 // indirect
	github.com/getlantern/golog v0.0.0-20190830074920-4ef2e798c2d7 // indirect
	github.com/getlantern/hex v0.0.0-20190417191902-c6586a6fe0b7 // indirect
	github.com/getlantern/hidden v0.0.0-20190325191715-f02dbb02be55 // indirect
	github.com/getlantern/ops v0.0.0-20190325191751-d70cb0d6f85f // indirect
	github.com/go-stack/stack v1.8.0 // indirect
	github.com/google/uuid v1.6.0 // indirect
	github.com/oxtoacart/bpool v0.0.0-20190530202638-03653db5a59c // indirect
	github.com/samber/lo v1.47.0 // indirect
	golang.org/x/text v0.19.0 // indirect
	gopkg.in/natefinch/npipe.v2 v2.0.0-20160621034901-c1b8fa8bdcce // indirect
)

// A copy of systray v1.2.2 with one small patch: separators that can be
// hidden (systray.AddSeparatorItem). See third_party/systray/KOUSHIN.md.
replace github.com/getlantern/systray => ./third_party/systray
