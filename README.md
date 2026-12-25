<div align="center">

<img src="assets/koushin.png" width="96" alt="Koushin">

# Koushin

**Discord Rich Presence and AniList sync for anime you watch in mpv.**

A small Windows tray app. You download it, run it, and forget it's there.

[![Release](https://img.shields.io/github/v/release/hyuzipt/Koushin?style=flat-square&color=c0392b&label=release)](https://github.com/hyuzipt/Koushin/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/hyuzipt/Koushin/total?style=flat-square&color=555)](https://github.com/hyuzipt/Koushin/releases)
![Windows](https://img.shields.io/badge/windows-only-555?style=flat-square&logo=windows)
![Go](https://img.shields.io/badge/go-1.23-555?style=flat-square&logo=go&logoColor=white)

<img src="assets/discord-rpc.png" width="380" alt="Koushin on Discord">

</div>

## Features

- **Rich Presence**: title, episode, cover art and a live progress bar that keeps up with seeking and pausing
- **AniList sync**: updates your progress once an episode is about 80% watched
- **Rewatch aware**: shows *Rewatching* when a show is already Completed or Repeating on your list
- **Smart matching**: parses release filenames, debrid/stream links and `E00`-numbered releases. If a match is wrong, pick the right entry once and it sticks for the whole series
- **Filler warnings**: optional heads-up from [animefillerlist.com](https://www.animefillerlist.com)
- **Openings & endings**: the tray menu shows the OP and ED of the episode you're watching, from [AnimeThemes](https://animethemes.moe). Click one to watch it there
- **Watch parties**: host a room and share an invite link. Friends' Discord status follows what you're watching, and their AniList can update too. No port forwarding needed
- **Manga too**: shows what you're reading in [Suwayomi](https://github.com/Suwayomi/Suwayomi-Server)
- **Koushin Wrapped**: your anime and manga year as a full-screen recap, with a card to save. It shows up in the tray menu at the end of the year (sign in to AniList for the full version)
- **Self-updating**: a one-click update check, a startup toggle and a Start Menu shortcut

## Quick start

**1.** Download `Koushin.exe` from the [latest release](https://github.com/hyuzipt/Koushin/releases/latest) and run it. There's no installer.

**2.** Turn on mpv's IPC pipe by adding this line to `%AppData%\mpv\mpv.conf`, then restart mpv:

```conf
input-ipc-server=\\.\pipe\mpv-pipe
```

**3.** Play something. Your status appears in Discord automatically.

Everything else is in the **tray menu** (right-click the icon). That's where you sign in to AniList, fix a wrong match, toggle each feature and check for updates.

## Watch parties

Watching with friends while one person screenshares on Discord? Koushin can keep everyone's status and list in sync:

1. **Host:** tray → **Watch party → Host a watch party**. An invite link is copied to your clipboard. Paste it in your Discord chat.
2. **Friends:** click the link (it opens Koushin), or use **Watch party → Join a watch party…** and type the room code.
3. While the host plays anime in mpv, everyone's Discord status shows it, just like their own. Tick **Also update my AniList** when joining to have your progress update whenever the host finishes an episode.

If you're signed in to AniList, Koushin shares your AniList name with the people in the party. It's only used for Koushin's private statistics and your yearly Wrapped (like who you watch with most). Untick **Share my AniList name with the party** on the join page to turn it off. Hosting uses the same choice.

Everyone connects out to a small relay server, so nobody needs to forward ports or change router settings. The room closes when the host ends it, or 10 minutes after the host goes offline.

<details>
<summary><b>Manga (Suwayomi)</b></summary>

<br>

If a [Suwayomi](https://github.com/Suwayomi/Suwayomi-Server) server is running at `http://localhost:4567`, Koushin shows the manga and chapter you're reading, with AniList cover art. The status clears after 2 minutes without a page turn. There's nothing to set up.

</details>

<details>
<summary><b>Environment variables</b></summary>

<br>

| Variable | Default | Description |
|---|---|---|
| `MPV_PIPE` | `\\.\pipe\mpv-pipe` | mpv IPC pipe path |
| `POLL_MS` | `250` | mpv polling interval in ms (min 200) |
| `HTTP_USER_AGENT` | `koushin/<version>` | User agent sent with API requests |
| `KOUSHIN_RELAY_URL` | built in | Watch party relay address |
| `SUWAYOMI_URL` | `http://localhost:4567` | Suwayomi server address |
| `SUWAYOMI_POLL_SEC` | `5` | Suwayomi polling interval (1-60) |
| `SUWAYOMI_READING_TIMEOUT_SEC` | `120` | Idle time before reading status clears (10-600) |

</details>

<details>
<summary><b>Troubleshooting</b></summary>

<br>

- **Nothing shows in Discord**: Make sure the Discord desktop app is running, *Settings → Activity Privacy → Share my activity* is on, and **Enable Discord Rich Presence** is checked in the tray.
- **mpv isn't detected**: Check the `input-ipc-server` line in `mpv.conf` and restart mpv.
- **Wrong anime is matched**: Use tray → **Select correct anime…** while the episode is playing. Your choice is remembered for the whole series.
- **Watch party invite link doesn't open Koushin**: Start Koushin once first (it registers `koushin://` links), then click the link again. Or join with the room code from the tray menu.
- **"AniList rate limited" in the tray tooltip**: AniList limits how many requests apps can make. Koushin waits and retries automatically.
- **Windows or your antivirus warns about Koushin**: Koushin isn't code-signed yet, so new versions can trigger SmartScreen ("Windows protected your PC" → **More info** → **Run anyway**) or a false antivirus detection until they build up reputation. Koushin doesn't run scripts or hidden programs, and updates are checked against the checksum GitHub publishes before they're installed. To check a download yourself, compare `Get-FileHash Koushin.exe` (PowerShell) with the SHA-256 shown next to the file on the release page, or upload it to [VirusTotal](https://www.virustotal.com). If Microsoft Defender flags it, you can report it as a false positive [here](https://www.microsoft.com/wdsi/filesubmission).

Settings, your AniList token, manual matches, the AnimeThemes cache (`animethemes.json`) and `koushin.log` are stored in `%AppData%\Koushin`.

Koushin also keeps private, encrypted statistics about your watching in that folder, used for your yearly Koushin Wrapped. They never leave your computer: no analytics, no cloud. Wrapped is made on your computer too, with your list and activity from AniList. For its "guess the opening" game, Koushin downloads one opening from AnimeThemes, keeps it in that folder and deletes it when the Wrapped period is over.

</details>

<details>
<summary><b>Build from source</b></summary>

<br>

You need [Go 1.23+](https://go.dev/dl/). Then, on Windows:

```bash
git clone https://github.com/hyuzipt/Koushin.git
cd Koushin
go build -trimpath -ldflags="-w -H=windowsgui" -o Koushin.exe
```

From macOS or Linux, cross-compile by prefixing the build with `GOOS=windows GOARCH=amd64`.

Builds made this way have statistics switched off; everything else works the same. Official releases are built with `.\build.ps1`, which adds the private statistics key (see [internal/stats/README.md](internal/stats/README.md)) and refreshes the exe's version information from `winres/winres.json`.

Watch parties need a relay server. To run your own, follow [relay/README.md](relay/README.md), then set `defaultRelayURL` in `config.go`.

</details>

<br>

<div align="center"><sub>MIT License</sub></div>
