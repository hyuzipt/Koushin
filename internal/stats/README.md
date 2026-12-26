# Koushin statistics (developer notes)

Koushin records local, encrypted statistics about how it's used. They are
used for the yearly recap, Koushin Wrapped (`wrapped.go`). This file explains how the system works, what it records, and
what it deliberately does **not** know.

Nothing here leaves the computer: no cloud storage, no analytics services, no
extra network requests. Statistics come only from things Koushin already does
(polling mpv, AniList syncs it was already making, Suwayomi polling that was
already happening for Discord, the AnimeThemes lookup the tray makes for the
OP/ED menu entries).

## Layout

```
internal/stats/
  codec.go      AES-256-GCM container format (headers, frames, nonces)
  key.go        THE key slot + key migration rules
  key_dev.go    development builds: no key -> statistics off
  key_release.go.example   template for the private release key file
  events.go     the event schema (what is recorded)
  tracker.go    turns mpv polls into watch sessions (playing-time rules)
  themes.go     OP/ED watched-or-skipped classification (see below)
  summary.go    aggregates (totals, per day/year/anime, records, streaks)
  journal.go    append-only monthly journals, repair of damaged files
  store.go      the actor goroutine: queue, batching, snapshots, recovery
internal/record/             opens the statistics and records events
internal/app/statistics.go   the watch sessions fed into them
```

## Storage

Folder: `%AppData%\Koushin\.state` (the folder is marked hidden on Windows; the
files inside are not, so normal overwrites keep working).

| File | Contents | Role |
|------|----------|------|
| `YYYY-MM.dat` | every event of that UTC month, one encrypted frame each | **source of truth**, append-only |
| `index.dat` | gzip'd JSON `Summary`, encrypted | cache; rebuilt from journals whenever missing, damaged or outdated |
| `session.dat` | live checkpoint (running app/watch/manga session) | crash recovery; removed on a clean exit |
| `*.damaged-<unix>` | untouched copy of a file that failed checks | kept for manual recovery, never deleted |

Monthly files keep each file small and make a full rebuild cheap (a scale test
of 5 years at 8 episodes a day: ~5 MB on disk, 43 KB summary, ~120 ms to open).

### Container format

```
header (8 bytes, authenticated as AAD of every frame):
  "KSTA" | format version (1) | kind (1 journal, 2 summary, 3 marker) | key ID | reserved
frames:
  uint32 LE length | 12-byte random nonce | ciphertext + 16-byte GCM tag
```

* Every encryption uses a fresh random 96-bit nonce from `crypto/rand`.
  Expected volume is a few thousand frames a year per installation, far below
  the random-nonce safety limit for one key (~2^32 messages).
* The header is authenticated, so swapping a file's kind or key ID is detected.
* Journal writes are appended and `fsync`'d; summary/marker writes go to a temp
  file, are `fsync`'d, then renamed over the old file (atomic on NTFS).

## Encryption key

AES-256-GCM with **one developer-generated, random 256-bit key shared by all
installations**. No per-user keys, no DPAPI, no passwords.

1. Generate a key once (PowerShell):
   ```powershell
   $b = New-Object byte[] 32; [Security.Cryptography.RandomNumberGenerator]::Fill($b); -join ($b | % { $_.ToString("x2") })
   ```
2. Copy `key_release.go.example` to `key_release.go` (gitignored) and paste the
   64 hex characters into it.
3. **Back the key up somewhere private, outside the repository.** Losing it
   means no future release can read anyone's existing statistics.
4. Build releases with `.\build.ps1` (or `go build -tags release ...`).

Without the key (any build without `-tags release`, or a key still set to the
placeholder) `ProductionCodec` returns `ErrNoKey` and Koushin simply runs with
statistics switched off. There is no fallback key.

### Changing the key

Don't, unless the key leaked. It requires an explicit migration:

1. Move the old key into `legacyKeys` under its current ID.
2. Put the new key in `key_release.go` and bump `productionKeyID`.
3. Ship a release; old files stay readable through `legacyKeys`. (Re-encrypting
   them is optional; new writes always use the new key.)

### When a file can't be decrypted

* **Nothing readable at all** (e.g. a build with a different key): `Open`
  returns `ErrKeyMismatch` and touches nothing. Statistics are off for that
  run; the files stay exactly as they were.
* **One damaged file / torn tail** (crash mid-write, disk error): the readable
  frames are kept, the original is renamed to `*.damaged-<unix>` and a clean
  copy is written. Statistics are never silently reset.
* Diagnostics go to `koushin.log` and never include the key.

## How watching is counted

Rule: *playing* counts, *paused* doesn't. No attention detection.

The tracker only credits time that mpv's position confirms: for each poll
interval it credits `min(wall time, position advance / speed + 0.6 s)`. That
automatically excludes sleep/hibernate, frozen mpv, buffering and Koushin
being suspended.

| Concept | Definition |
|---------|------------|
| session | one continuous play of one file (ends on file change, mpv close, idle, app exit, or a pause > 2 h) |
| playing time (`PlaySec`) | wall-clock time while playing; what "time watched" means |
| content time (`ContentSec`) | media time covered (differs from playing time at speeds ≠ 1×) |
| seek | position jump outside what normal playback explains; seek time isn't credited |
| restart | jump back to the start (≤ max(5 s, 3%)) from ≥ max(60 s, 20%) |
| completed | furthest naturally-played position ≥ 80% (same threshold as AniList sync) |
| reached end | ≥ 95% |
| glimpse | session under 30 s of playing time; kept, but not counted as a viewing |
| coverage | merged ranges of the episode actually played (up to 128 ranges) |
| rewatch | an episode already completed before (local) or AniList status REPEATING |
| sitting | sessions with gaps < 30 min; marathon = 3+ completed episodes in one sitting |
| streak day | a day with ≥ 60 s of playing time |
| played ranges (`Played`) | the coverage ranges themselves, `[from, to]` seconds |
| seek list (`Seeks`) | `[from, to, at]` per jump (`at` = real seconds since the session started), first 64 kept; the counters still count all |

Days and hours use the local time zone stored with each event; sessions that
cross midnight are split by hour buckets. Sessions shorter than 5 s of playing
time aren't recorded.

Crash handling: the live session is checkpointed every 30 s into
`session.dat`; after a crash it's recovered on the next start (losing at most
~30 s) and an `app.unclean` event is recorded.

## Inside an episode (0.3.5+)

Recorded per watch session, so a recap can tell *where* things happened:

| Field | Source | Why it can't be reconstructed later |
|-------|--------|-------------------------------------|
| `Played`, `Seeks` | the tracker (no extra mpv requests) | positions are only known while playing |
| `Chapters` | mpv `chapter-list`, read once per file after it loads (≤ 32, titles ≤ 40 chars) | the file is gone afterwards |
| `AudioLang`, `SubLang`, `HasSubs` | mpv `current-tracks/...`, read once per file at the same time | sub vs dub; only the file knows. A track switched mid-episode isn't seen |
| `Themes` | the AnimeThemes lookup the tray already made for this episode | which OP/ED an episode had (`Exact` = AnimeThemes' episode ranges place it there) |

The seek list is a fixed-size array in the tracker, so recording a seek never
allocates (verified by a test, like the normal playback path).

### OP/ED: watched or skipped

`ClassifyThemes` (themes.go) runs over a set of watch sessions (e.g. one year
of `watch` events) and classifies each exact OP/ED of each watched episode.
All sessions of an episode are combined. Nothing goes online; no audio
analysis; no external skip-time services.

| Method | Confidence | Rule |
|--------|------------|------|
| `chapters` | high | a chapter titled Opening/OP/Intro (or Ending/ED/Credits): ≥ 70% of it played = watched; ≤ 30% played and jumped over (or, for the ED, stopped at it) = skipped |
| `played` | high | OP: the first 10 min (or half the episode) played without a gap = watched, wherever the OP is. ED: playback reached the last 20 s with no gap in the last 4 min (or quarter) = watched |
| `pattern` | medium (3+ episodes), low (2) | the user's own habits in the same show: a 60-150 s jump starting at a similar position (± 45 s, length ± 30 s) in several episodes = OP/ED skipped; stopping a similar time (60-240 s, ± 20 s) before the end of several completed episodes = ED skipped. Quick seeks in a row (≤ 5 s apart) are one jump. One episode alone is never a skip |
| (none) | - | unknown |

Careful cases are covered by tests: cold opens, episode 1 without an OP,
post-credits scenes, next-episode previews (stopping ~30 s before the end is
not an ED skip), arrow-key seeking, one-off seeks, resumed episodes.

For a recap:

* Use only `Reliable()` results (high/medium) for skip statistics, and show
  the coverage (`ThemeCoverage`: "based on 84% of your episodes").
* "The opening that played in your episodes the most" is
  `CountThemes(...).Episodes`: always available (counted per watched episode,
  no classification needed). "You listened to it X times" is `Watched`.
* Some of these are estimates: say so in one short line, somewhere
  unobtrusive.

## Summary rebuilds

`index.dat` is only a cache. Bump `SummaryVersion` whenever a rule in
`summary.go` changes: the next start rebuilds everything from the journals
with the new rules. Raw events are never rewritten.

## Performance

* One goroutine owns all state; callers only do a non-blocking channel send
  (queue of 512; if it's ever full the event is dropped and counted).
* Journal writes are batched every 30 s; the summary is saved every 15 min and
  on exit; a 1-minute tick handles uptime and the crash checkpoint.
* The tracker's per-poll path allocates nothing (verified by a test).

## What Koushin can't know (important for a future recap)

Never claim something Koushin didn't track:

* Nothing before the first version with statistics (0.3.3). Earlier watching
  only exists on AniList.
* Watching outside mpv, in another player, or on another computer.
* Watching while Koushin wasn't running.
* Where seeks, chapters, OP/ED and audio/subtitle languages happened: only
  from 0.3.5 on. OP/ED only for episodes whose anime AnimeThemes knows and
  that were looked up while playing (no network, no lookup = no themes).
* Whether an OP/ED was really watched when there are no chapters and no
  clear pattern (see above): those stay *unknown*.
* Manga reading is only seen while Suwayomi tracking **and** Discord Rich
  Presence are on (that's when Koushin polls Suwayomi). Suwayomi only reports
  when a page was last read, so reading time is the window between the first
  and last page turn of a session, not exact time.
* Watch-party companions: only people whose Koushin shares their AniList
  account (on by default, can be turned off on the join page) are known, by
  AniList ID and name. Nothing at all is recorded about anyone else, and
  companions only exist from 0.3.3 on. "Time together" is your playing time
  while they were in the room (`WatchSession.With`); time in the room playing
  or not is `PartyInfo.People`. The room membership itself is kept only in
  memory (`Presence`, one day).

### AniList history limitations

A recap comparing Koushin with AniList should keep in mind:

* AniList's activity feed has no exact watch time; progress updates can be
  merged into one activity ("watched episodes 3 - 7") and can be deleted.
* Manual list edits, imports and other apps change progress without any
  "watched" signal.
* Score, status dates and rewatch counts are user-editable at any time.
* Koushin records only the AniList calls it already makes (matches, syncs,
  rate limits). It never queries AniList just for statistics.
