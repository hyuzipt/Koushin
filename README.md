<div align="center">

<img src="assets/koushin.png" width="128" alt="Koushin">

# Koushin

**Shows the anime you watch in mpv on Discord, and keeps your AniList up to date.**

A tiny Windows tray app. You download it, run it,<br>
and forget it's there.

[![Release](https://img.shields.io/github/v/release/hyuzipt/Koushin?style=flat-square&color=c0392b&label=release)](https://github.com/hyuzipt/Koushin/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/hyuzipt/Koushin/total?style=flat-square&color=555)](https://github.com/hyuzipt/Koushin/releases)
![Rust](https://img.shields.io/badge/rust-555?style=flat-square&logo=rust&logoColor=white)
![Windows](https://img.shields.io/badge/windows-only-555?style=flat-square)
[![License](https://img.shields.io/badge/license-MIT-555?style=flat-square)](LICENSE)

<img src="assets/discord-rpc.png" width="431" alt="Watching Naruto on Discord">

| Download | Memory | Accounts needed | Setup |
|:---:|:---:|:---:|:---:|
| **2.4 MB** | **5 MB** | None (AniList is optional) | One line in `mpv.conf` |

</div>

## Features

- **Discord status**: title, episode, cover and a progress bar that follows seeking and pausing
- **AniList sync**: your progress is saved once you've watched 80% of an episode, rewatches too
- **Finds the right anime**: reads messy file names, stream links, episode 0 and numbers that count on over seasons. If it's wrong, pick the right one once and it's remembered for the whole series
- **Watch parties**: share a link, and everyone's Discord and AniList follow what the host plays
- **Openings and endings**: the tray menu shows the ones of your episode, from [AnimeThemes](https://animethemes.moe)
- **Filler warnings**: a heads-up from [animefillerlist.com](https://www.animefillerlist.com), if you want it. Your Wrapped counts fillers either way
- **Manga too**: shows what you're reading in [Suwayomi](https://github.com/Suwayomi/Suwayomi-Server)
- **Koushin Wrapped**: your year in anime and manga, with mini games and a card to save. It shows up in the tray menu in December
- **Light**: it sleeps until mpv or Discord has something new

## Quick start

**1.** Download `Koushin.exe` from the [latest release](https://github.com/hyuzipt/Koushin/releases/latest) and run it. There's no installer.

**2.** Add this line to `%AppData%\mpv\mpv.conf`, then restart mpv:

```conf
input-ipc-server=\\.\pipe\mpv-pipe
```

**3.** Play something. It shows up on Discord by itself.

Everything else is in the **tray menu**: right-click the icon to sign in to AniList, fix a wrong match, turn features on or off and check for updates.

## Watch parties

For when you watch together and one person shares their screen.

1. **Host:** open **Watch party → Host a watch party** in the tray menu. The invite link is copied, so just paste it in your chat.
2. **Friends:** click the link, or use **Join a watch party…** and type the room code.
3. Play something. Everyone's Discord shows it like their own, and friends who tick **Also update my AniList** get their progress saved too.

Nobody has to forward ports: everyone connects to a small relay server. The room closes when the host ends it, or 10 minutes after the host goes offline.

If you're signed in, the people in the party can see your AniList name. It's only used for your own statistics, like who you watch with the most. Untick **Share my AniList name with the party** on the join page to turn it off, also for when you host.

## Your data stays yours

- **On your computer**: settings, your AniList login, the log and your statistics are in `%AppData%\Koushin`
- **TorBox links**: if a link from the TorBox API doesn't say what the file is called, Koushin asks TorBox, with the key that's in the link. The key is never saved or sent anywhere else
- **Private statistics**: Koushin remembers what you watch for your Wrapped. It's encrypted and never uploaded
- **Wrapped is made on your computer too**, from those statistics and your AniList. It's deleted when its time is over. The cards you saved and your statistics stay

## More

<details>
<summary><b>Something doesn't work?</b></summary>

<br>

- **Nothing shows on Discord**: the Discord desktop app has to be open, *Settings → Activity Privacy → Share my activity* has to be on, and **Enable Discord Rich Presence** has to be checked in the tray menu.
- **mpv isn't found**: check the `input-ipc-server` line in `mpv.conf` and restart mpv.
- **It's the wrong anime**: use **Select correct anime…** in the tray menu while the episode is playing.
- **The invite link doesn't open Koushin**: start Koushin once, then click the link again. Or join with the room code.
- **"AniList rate limited" in the tooltip**: AniList only allows so many requests. Koushin waits and tries again by itself.
- **Windows or your antivirus complains**: Koushin isn't signed, so Windows doesn't know new versions yet. Click **More info → Run anyway**. To check your download, compare `Get-FileHash Koushin.exe` in PowerShell with the SHA-256 on the release page, or upload it to [VirusTotal](https://www.virustotal.com). You can report a false alarm to Microsoft [here](https://www.microsoft.com/wdsi/filesubmission).

Still stuck? [Open an issue](https://github.com/hyuzipt/Koushin/issues) and say what `koushin.log` in `%AppData%\Koushin` says.

</details>

<details>
<summary><b>Manga from Suwayomi</b></summary>

<br>

If [Suwayomi](https://github.com/Suwayomi/Suwayomi-Server) runs at `http://localhost:4567`, there's nothing to set up. Discord shows the manga, the chapter and the cover, until you haven't turned a page for 2 minutes. You can turn it off with **Show manga from Suwayomi** in the tray menu.

</details>

<details>
<summary><b>Environment variables</b></summary>

<br>

| Variable | Default | |
|---|---|---|
| `MPV_PIPE` | `\\.\pipe\mpv-pipe` | The pipe from `mpv.conf` |
| `KOUSHIN_RELAY_URL` | built in | Your own watch party relay |
| `SUWAYOMI_URL` | `http://localhost:4567` | Where Suwayomi is |
| `SUWAYOMI_POLL_SEC` | `5` | How often to look for a new page, 1 to 60 seconds |
| `SUWAYOMI_READING_TIMEOUT_SEC` | `120` | When the manga goes away without a new page, 10 to 600 seconds |
| `HTTP_USER_AGENT` | `koushin/<version>` | How Koushin introduces itself to websites |

</details>

<details>
<summary><b>Build it yourself</b></summary>

<br>

You need [Rust](https://rustup.rs) on Windows, with the C++ build tools that its installer offers.

```powershell
git clone https://github.com/hyuzipt/Koushin.git
cd Koushin
cargo build --release
```

The exe is `target\release\Koushin.exe`. It has no statistics and no Wrapped, because the key for those is only in the official releases. Everything else works the same. `cargo test` runs all of Koushin against a fake mpv, Discord and AniList.

To run your own watch party relay, follow [relay/README.md](relay/README.md).

</details>

---

File names are read by [Echidna](https://github.com/hyuzipt/Echidna), made for Koushin. [MIT licensed](LICENSE).
