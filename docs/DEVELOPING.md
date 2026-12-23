# Working on Fileflop

Fileflop is a server (Rust) and a page drawn with [egui](https://github.com/emilk/egui) in WebAssembly, shipped as
one Docker image. You need Rust (stable, <https://rustup.rs>) and, for the image, Docker with buildx. The tests need
no network.

## Performance checks

Run the following command to see the measurements from the workspace tests.

```sh
cargo test -p fileflop-server performance_ -- --nocapture --test-threads=1
```

- Upload accounting compares 100 lookups across 20 unfinished uploads with a fresh disk scan for each lookup.
  The per-person cache in `upload_pieces/reservations.rs` reconciles on upload start, piece completion or
  interruption. The hourly cleanup evicts idle caches. A restart reloads the byte counts on first use.
- Search persistence in `search/persistence.rs` compares a 10,000-document snapshot with a batch of 100
  replacements. The test replays the batch against the original snapshot and checks the resulting bytes.
  The server keeps atomic snapshots. A journal would also need recovery from partial writes, deletions,
  compaction and cleanup of extracted text after a crash.
- Folder listings in `performance.rs` compare encoding and decoding all entries with the first 250 after
  a global name sort. The test uses 10,000, 50,000 and 100,000 synthetic entries. It excludes directory
  reads, compression, network and browser rendering. Paging would need a stable snapshot across requests
  and support for selection, filtering and sorting across unloaded rows.

The tests run in the ordinary CI suite. Size ratios and correctness checks are portable. Time limits catch
large regressions only. Compare timings on the same machine and build profile.

### Local reference measurements

Median of three runs on Apple Silicon with the optimized Cargo test profile. These are isolated operations
on synthetic data, with warm filesystem caches. They do not measure upload throughput or page load time.

| Operation | Baseline | Alternative |
|---|---:|---:|
| 100 lookups across 20 uploads | 64.11 ms scanning disk | 0.035 ms cached |
| Write 100 changes among 10,000 documents | 2.09 ms snapshot | 0.22 ms replacement batch |
| Encode and decode 100,000 entries or the first 250 | 30.59 ms full listing | 0.090 ms first page |

The snapshot was 1,207,810 bytes and the batch 11,681 bytes. The local saving was under 2 ms per
checkpoint, so keep snapshots until larger deployments show sustained write pressure. The uncompressed
listing fell from 11,877,781 to 28,531 bytes for a first page, but the global sort still took 17.28 ms.
Prioritize measuring actual browser transfer and memory use on large folders before changing the listing API.

## Build and run

Without Docker, against a scratch data folder (never your own home folder):

```sh
rustup target add wasm32-unknown-unknown                 # once
cargo install --locked wasm-bindgen-cli@<version>        # once; the version of wasm-bindgen in Cargo.lock
scripts/web.sh                                           # the page, into target/web
FILEFLOP_DATA=/tmp/fileflop-scratch cargo run -p fileflop-server
```

Then open http://localhost:8080. `scripts/web.sh dev` builds the page faster, unoptimised.

```sh
cargo test                # the tests; they use scratch folders only, and start their own servers on free ports
cargo run -p fileflop-server -- --version
cargo test --release -p fileflop-web --features picture -- --ignored --nocapture measure_frames   # how long a frame of the list takes (crates/web/src/measure.rs)
```

A picture of the page without a browser, for checking how a change looks:

```sh
cargo run -- --screenshot shots/now.png                  # dark (Ember); shots/ is ignored by git
FILEFLOP_SHOT_THEME=sand FILEFLOP_SHOT_SIZE=640x520 cargo run -- --screenshot shots/small.png
FILEFLOP_SHOT_PLACE=settings FILEFLOP_SHOT_ZOOM=1.5 cargo run -- --screenshot shots/settings.png
FILEFLOP_SHOT_SEALED=1 FILEFLOP_SHOT_PLACE=panel:mounts cargo run -- --screenshot shots/sealed.png   # a made-up encryption key: the sample bucket is an encrypted one
FILEFLOP_SHOT_CLICK="1210,29" cargo run -- --screenshot shots/details.png   # click there first (up to three, "x,y;x,y")
FILEFLOP_SHOT_PROGRAMS=1 FILEFLOP_SHOT_PLACE=folder:/Installers FILEFLOP_SHOT_CLICK="d:380,394" cargo run -- --screenshot shots/opening.png   # made-up programs, a disk image and files of no known kind; "d:x,y" double-clicks (here a file that isn't text: downloaded)
FILEFLOP_SHOT_PLACE=panel:sign-in FILEFLOP_SHOT_FIND_SETTING="bind dn" cargo run -- --screenshot shots/ldap.png   # a page of the control panel (Sign-in: the ways in at the left, the login screen and who may sign in at the right; a field of one that is off shows once found)
FILEFLOP_SHOT_PLACE=panel FILEFLOP_SHOT_SIZE=640x520 cargo run -- --screenshot shots/panel-list.png   # the control panel's list, in a small window
FILEFLOP_SHOT_AS=member FILEFLOP_SHOT_PLACE=settings cargo run -- --screenshot shots/member.png   # signed in as a member (riley)
FILEFLOP_SHOT_DRAG="518,395;315,200" FILEFLOP_SHOT_DRAG_HOLD=1 cargo run -- --screenshot shots/drag.png   # a drag, still held
FILEFLOP_SHOT_TILES=1 cargo run -- --screenshot shots/tiles.png # the files as tiles instead of a list
FILEFLOP_SHOT_LIST="created,made_by,tags,ending,-size" FILEFLOP_SHOT_WIDTHS="changed=90,tags=260,details=520,columns=320" cargo run -- --screenshot shots/widths.png   # the list's columns on (or "-" off), widths as if pulled (a column's id; details; columns)
FILEFLOP_SHOT_COLUMNS=1 FILEFLOP_SHOT_PLACE=folder:/Projects/Website cargo run -- --screenshot shots/columns.png   # as columns, three folders deep (folder:<path> opens any folder; /Music is empty)
FILEFLOP_SHOT_MAIL=1 FILEFLOP_SHOT_PLACE=panel:mail cargo run -- --screenshot shots/mail.png   # made-up mail settings and mail log
FILEFLOP_SHOT_COMMENTS=1 FILEFLOP_SHOT_CLICK="680,380;1121,91" cargo run -- --screenshot shots/comments.png   # made-up comments; a file's Comments tab
FILEFLOP_SHOT_ENCRYPT=ask,password FILEFLOP_SHOT_DIALOG=encrypt cargo run -- --screenshot shots/encrypt.png   # when downloads are encrypted, a made-up default password, and the "Download encrypted…" dialog (ask: the one "Ask me every time" shows; made: a made password)
FILEFLOP_SHOT_DIALOG_FIRST=move FILEFLOP_SHOT_DIALOG=delete cargo run -- --screenshot shots/delete.png   # "Move to…", then "Move to the trash?" in its place (also delete-many, for-good, for-good-many, rename, new-folder, zip, empty-trash)
FILEFLOP_SHOT_UPLOAD=many cargo run -- --screenshot shots/upload.png   # made-up uploads on the uploads card (also start, one, finishing, reading, failed, stopped, two; waiting and going-on: a file in pieces that lost its connection)
FILEFLOP_SHOT_KEYS=shown FILEFLOP_SHOT_PLACE=settings FILEFLOP_SHOT_SCROLL=700 cargo run -- --screenshot shots/keys.png   # made-up keys, and a new one's box (=1: without it; panel:keys too)
FILEFLOP_SHOT_PLACE=collection cargo run -- --screenshot shots/collection.png   # the first sample collection, open
FILEFLOP_SHOT_COLLECTIONS=shared FILEFLOP_SHOT_AS=member FILEFLOP_SHOT_PLACE=collection:lent:Website cargo run -- --screenshot shots/lent.png   # a collection shared with riley, walked into its folder "Website" (without :Website: its list; as the admin with FILEFLOP_SHOT_DIALOG_FIRST=none FILEFLOP_SHOT_DIALOG=collection-share: the share dialog)
FILEFLOP_SHOT_LANG=de FILEFLOP_SHOT_PLACE=panel:languages cargo run -- --screenshot shots/de.png   # in that language (nl, de, fr, es): the server's default and the admin's own; with FILEFLOP_SHOT_ENV=1 set by the environment, locked
FILEFLOP_SHOT_STARRED=1 FILEFLOP_SHOT_PLACE=starred cargo run -- --screenshot shots/starred.png   # stars in My files and in a made-up section "Team" (=away: also one whose stars can't be read)
FILEFLOP_SHOT_PLACE="look:/Notes/Markdown sample.md" cargo run -- --screenshot shots/md.png   # a file looked at (FILEFLOP_SHOT_MD=text: Markdown as its text); made-up files go in Notes first
FILEFLOP_SHOT_PLACE="edit:/Notes/feed.xml" FILEFLOP_SHOT_CLICK="1145,28" cargo run -- --screenshot shots/xml.png   # a file in the text editor, "Format" pressed (also settings.json, broken.json)
FILEFLOP_SHOT_PLACE="look:/Notes/Markdown sample.md" FILEFLOP_SHOT_DRAG="715,168;300,307" FILEFLOP_SHOT_COPY=1 cargo run -- --screenshot shots/select.png   # words selected by a drag across blocks, then Ctrl/Cmd+C: prints `copied: "…"` (never put on the clipboard); FILEFLOP_SHOT_DRAG_AT=<frame> begins it later; "copy" in FILEFLOP_SHOT_PRESS is the same key
FILEFLOP_SHOT_PLACE="look:/Notes/Markdown sample.md" FILEFLOP_SHOT_FIND=bed FILEFLOP_SHOT_PRESS="F3;shift+F3" cargo run -- --screenshot shots/find.png   # Ctrl+F pressed and "bed" typed, then those keys ("type:XX" types; also edit:; clicks come after)
FILEFLOP_SHOT_LOOKS=1 FILEFLOP_SHOT_TAB_ICON=logo FILEFLOP_SHOT_PLACE=panel:looks FILEFLOP_SHOT_SCROLL=300 cargo run -- --screenshot shots/tab-icon.png   # Branding with a made-up logo chosen as the tab icon (orange, dark, white, plain, folder, logo)
FILEFLOP_SHOT_LINKS=1 FILEFLOP_SHOT_LOOKS=1 FILEFLOP_SHOT_PLACE=panel:links cargo run -- --screenshot shots/links.png   # two sharing links, a name and a picture of its own (FILEFLOP_SHOT_FEATURES=off: the four features off)
FILEFLOP_SHOT_FIELDS=1 FILEFLOP_SHOT_PLACE="search:invoice" FILEFLOP_SHOT_CLICK="335,170" cargo run -- --screenshot shots/fields.png   # made-up sets of fields and values (=columns: two as list columns; panel:fields)
FILEFLOP_SHOT_ENV=1 FILEFLOP_SHOT_PLACE=panel:sign-in cargo run -- --screenshot shots/env.png   # made-up settings from the environment, shown locked
FILEFLOP_SHOT_SIGN_IN_ROWS=150 FILEFLOP_SHOT_PLACE=panel:sign-in FILEFLOP_SHOT_CLICK="970,505" FILEFLOP_SHOT_PRESS='paste:staff\nsales\nlegal' cargo run -- --screenshot shots/rows.png   # that many made-up groups and people who may sign in (=3 too; with FILEFLOP_SHOT_ENV=1 the groups the environment's, locked); the OIDC groups' field clicked and three lines pasted ("paste:" with "\n" for a line end)
FILEFLOP_SHOT_PLACE=search FILEFLOP_SHOT_SEARCH=shelves cargo run -- --screenshot shots/search.png   # a search, with what was found inside files
FILEFLOP_SHOT_AS=member FILEFLOP_SHOT_HOMES=off cargo run -- --screenshot shots/no-home.png   # My files off for members (=nowhere: riley has no place at all; with FILEFLOP_SHOT_ENV=1 and panel:features, locked)
FILEFLOP_SHOT_AS=member FILEFLOP_SHOT_PLACE=settings FILEFLOP_SHOT_CLICK="400,122" FILEFLOP_SHOT_STORAGE=earlier cargo run -- --screenshot shots/storage.png   # a member's External storage tab: =on members may add (with FILEFLOP_SHOT_ENV=1 and panel:features, locked); =earlier riley added an FTP server, then it was switched off; =own it stays on
FILEFLOP_SHOT_PLACE=panel:mounts FILEFLOP_SHOT_EDIT_MOUNT="Windows share" FILEFLOP_SHOT_MOUNT_TRIED=failed cargo run -- --screenshot shots/edit-mount.png   # a storage's edit form (also "Old server", "Bucket", "Drawings"; "page:<name>": only its page), with a made-up answer of "Try it" (=works or =failed; nothing is connected); with FILEFLOP_SHOT_AS=member, FILEFLOP_SHOT_STORAGE=own, FILEFLOP_SHOT_PLACE=settings and a click on its tab: "Riley's FTP"
FILEFLOP_SHOT_PADS=shared FILEFLOP_SHOT_PLACE=pads FILEFLOP_SHOT_DIALOG_FIRST=none FILEFLOP_SHOT_DIALOG=pad-share cargo run -- --screenshot shots/pad-share.png
FILEFLOP_SHOT_USAGE=full FILEFLOP_SHOT_PLACE=panel:start FILEFLOP_SHOT_SCROLL=600 cargo run -- --screenshot shots/usage.png   # the Overview's "What takes the room" with made-up figures (also counting, again, empty, cut, few)
FILEFLOP_SHOT_ROOM=95,sealed FILEFLOP_SHOT_SIZE=640x520 cargo run -- --screenshot shots/room.png   # the foot of the side list with made-up figures: =10, 95, counting, disk, disk-full; with ,sealed, ,open or ,converting
FILEFLOP_SHOT_PADS=pasted FILEFLOP_SHOT_PLACE=pads cargo run -- --screenshot shots/pad-pasted.png   # two made-up pictures put into the open pad, as a paste does   # shared pads in the Scratchpad, and the share dialog of one (without the last three: the list; FILEFLOP_SHOT_CLICK="1055,232": the one shared with the admin)
FILEFLOP_SHOT_SIDE_DEFAULT=photos,trash FILEFLOP_SHOT_SIDE_HIDE=recent,pads FILEFLOP_SHOT_PLACE=settings cargo run -- --screenshot shots/side-rows.png   # rows hidden by the admin's defaults, and by the person (names: photos, recent, starred, shared, trash, shared-with-me, collections, folders, pads); panel:starts for the admin's card
FILEFLOP_SHOT_ORDER=1 FILEFLOP_SHOT_CLICK="r:100,264" cargo run -- --screenshot shots/order.png   # the side list in a made-up order of one's own, a row's menu opened by a right click ("r:x,y")
FILEFLOP_SHOT_DRAG="100,336;100,218" FILEFLOP_SHOT_DRAG_HOLD=1 cargo run -- --screenshot shots/move-row.png   # a side row being moved, the line where it goes
FILEFLOP_SHOT_SIZE=640x520 FILEFLOP_SHOT_CLICK="34,29" FILEFLOP_SHOT_SCROLL=600 FILEFLOP_SHOT_SCROLL_AT="180,190" cargo run -- --screenshot shots/side.png   # the side list, scrolled
FILEFLOP_SHOT_PADS=1 FILEFLOP_SHOT_PLACE=pads FILEFLOP_SHOT_PAD_VIEW=nowrap,large FILEFLOP_SHOT_SCROLL=0 FILEFLOP_SHOT_SCROLL_SIDE=300 FILEFLOP_SHOT_SCROLL_AT="500,400" cargo run -- --screenshot shots/pads.png   # ten made-up pads, the newest open, its text not wrapped, large, scrolled sideways
FILEFLOP_SHOT_ADDRESS="/files/{home}/Projects/Website?select=index.html" cargo run -- --screenshot shots/address.png   # opened at an address ({home}: the first place's id); the address and the title it ends at are written out
FILEFLOP_SHOT_MEDIA=1 FILEFLOP_SHOT_PLACE="look:/Media/Morning song.mp3" cargo run -- --screenshot shots/sound.png   # made-up video and sound files in Media; what is around the sound player (the browser's player itself isn't drawn); =cant and "look:/Media/Evening walk.mkv": the card of a file the browser can't play
FILEFLOP_SHOT_PADS=1 FILEFLOP_SHOT_PLACE=pads FILEFLOP_SHOT_PAD_VIEW=preview FILEFLOP_SHOT_PRESS="alt+ArrowDown;alt+ArrowDown" cargo run -- --screenshot shots/pads-keys.png   # with the Markdown preview, two pads down by the keys (without FILEFLOP_SHOT_FIND, FILEFLOP_SHOT_PRESS starts at frame 70)
```

It starts a second, private server for the picture (a scratch data folder that is removed afterwards, a free port
on this computer only, an admin whose password is made up for the one run, the sample files), draws the page
signed in, in a window that doesn't take the focus, and saves it. A Fileflop that is running, and `FILEFLOP_DATA`,
are left alone. This is the server's `picture` feature: on for `cargo build`, off in the image
(`--no-default-features`), which stays without window code.

What the server reads from its environment:

| Variable | Default | What it is |
|---|---|---|
| `FILEFLOP_DATA` | `data` (`/data` in the image) | Everything Fileflop keeps: accounts, settings, homes, thumbnails |
| `FILEFLOP_ADDR` | `0.0.0.0:8080` | Where it listens |
| `FILEFLOP_WEB` | `target/web` (`/usr/share/fileflop/web` in the image) | The page's files |
| `FILEFLOP_CRAFTS` | not set (`/usr/share/fileflop/crafts` in the image) | The crafts' command-line programs, `<craft>-cli`, for agents working inside documents; not set: those tools aren't there |
| `FILEFLOP_PUBLIC_URL` | `http://localhost:8080` | The address people use: for sharing links, sign-in through a provider, and `Secure` cookies when it is https |
| `FILEFLOP_ADMIN_PASSWORD` | not set | Only on a first start with no accounts: makes an admin called `admin` with this password |
| `FILEFLOP_LOG_DAYS` | `90` | Days the activity log (`<data>/log/<day>.jsonl`) is kept |
| `FILEFLOP_TAB_ICON` | not set (the control panel's, `orange` at first) | The browser tab's icon: `orange`, `dark`, `white`, `plain`, `folder`, `logo`. Read in `env::apply`, kept as `env::State::tab_icon` |
| `FILEFLOP_LINK_DAYS` | not set (the control panel's, `30` at first) | Days a new sharing link works; `0`: new links don't end; at most `3650`. Read in `env::apply`, kept as `env::State::link_days`; the page is told through `control::settings_shown` |
| `FILEFLOP_TRUST_PROXY` | not set | `1`: the address of a request is the last one in `X-Forwarded-For` (only behind a proxy nobody can go around) |
| `FILEFLOP_SIGN_IN_APPROVAL` | not set (the control panel's, off at first) | `true`: someone of OIDC or LDAP who isn't named or in a group gets a waiting account at their first sign-in (`Accounts::knock`), for an admin to approve or refuse. Read in `env::apply`, and written to the accounts file like the groups |
| `FILEFLOP_MEMBERS_STORAGE_PRIVATE` | not set | `1`: FTP, S3 and SMB storage that members add may be inside the network too (else only addresses outside it are connected to: `remote::reachable`) |
| `FILEFLOP_MY_FILES_FOR_MEMBERS` | `1` | `0`: people who are not admins have no "My files" (`Accounts::no_member_homes`, read in `roots_for`) |
| `FILEFLOP_MEMBERS_ADD_STORAGE` | `0` | `1`: people who are not admins may add FTP, S3 or SMB storage of their own (`Accounts::members_add_storage`, checked at `AdminOp::AddMount`) |
| `FILEFLOP_HOME_QUOTA_MB` | not set | The storage quota of everyone's own files who has none of their own or of a group, in MB (`Accounts::home_quota_mb`, used by `Accounts::space_of`); `0`: none |
| `FILEFLOP_OIDC_…`, `FILEFLOP_LDAP_…`, `FILEFLOP_MAIL_…`, `FILEFLOP_EMBEDDINGS_…`, `FILEFLOP_SECTION_<n>_…`, `FILEFLOP_MOUNT_<n>_…` | not set | Sign-in, e-mail, search by meaning, sections and mounts (the README has the table). Read by `env.rs` at every start; the names are in `crates/shared/src/env.rs` |

Settings from the environment (`env.rs`): `http::start` takes them as an `env::Env` (`serve` the process's own; tests
and the picture program make one up, so no test depends on whoever runs it). They go into the accounts in memory;
`Accounts::save` writes `env::for_disk` instead, which puts the file's own values back where the environment sets
them and leaves out its sections and mounts (only their ids and names are kept, in `env_places`, to tell at the
next start which are gone). The page learns what is set from `AdminView::env` and draws it with
`widgets::env_field`/`env_check`; the server refuses a change in `env::guard` and `env::not_a_place_of_it`.
`FILEFLOP_SHOT_ENV=1` gives the picture program made-up ones (`FILEFLOP_SHOT_PLACE=panel:sign-in`, `panel:mail`,
`panel:sections`, `panel:mounts`).

## The image

```sh
docker build -t fileflop .                                  # this computer's platform
docker run --rm -p 8080:8080 -v fileflop-data:/data fileflop
docker build --build-arg WITH_OFFICE=0 -t fileflop .       # without LibreOffice (much smaller; no office thumbnails)
```

The Rust build runs on the build computer's own platform and makes the server for amd64 and arm64 with
cargo-zigbuild, so building both on a Mac needs no emulation for Rust. The page is built once (it is the same for
both). The image is Debian (slim) with the helper programs Fileflop uses for thumbnails, and runs as uid 10001 with
`/data` as its volume.

## Making a release

```sh
scripts/release.sh --build-only   # both platforms, the programs looked inside, the image tried; nothing leaves this computer
FILEFLOP_LAB_IMAGE=<registry>/<name> scripts/release.sh --lab   # the same, then pushed there as <version>-<commit>, to try it out
FILEFLOP_LAB_IMAGE=<registry>/<name> scripts/release.sh         # the release: that same image copied to ghcr.io, the tag, the GitHub release
```

No release is built on GitHub: the image is built on your own computer for linux/amd64 and linux/arm64, tried in a
registry of your own, and the release copies exactly that image to `ghcr.io/pezzking/fileflop:<version>` and
`:latest`, makes the tag `v<version>` and the GitHub release with `docs/releases/<version>.md`. The version is the
one in `Cargo.toml` (raise it first). The release asks before it pushes, and stops when `--lab` wasn't run on the
commit being released. GitHub Actions only run the tests (`.github/workflows/ci.yml`).

## How a request is kept safe

- Every `/api` request except the state (which holds the name and looks), `looks/picture`, making the first admin, and signing in and out needs a session or a key (`ff_session`: `HttpOnly`, `SameSite=Strict`,
  `Secure` when the public address is https). Every request that changes something must carry the `X-Fileflop`
  header, which a page on another site can't send without the browser asking Fileflop first (and it never agrees).
- The page names files by a folder (`root`) and a path inside it. The server finds the folder among the person's
  own (`accounts::roots_for`), joins the path, resolves links and `..`, and refuses anything that lands outside it
  or in Fileflop's own `.fileflop` folder (`api::Place::find`, `share::inside`). A folder someone shared with the
  person is one more such folder (`RootKind::Shared`, from `accounts::shares`), checked the same way with that
  folder as the limit; what only its owner may do (the trash, sharing links) is refused there (`sharing.rs`).
- A collection someone shared with the person (`collection_share.rs`) is never a place: only reading goes through it
  (`api::place_and_path`, the routes that read one thing). At every request the share must reach the person now,
  the owner's account must work and may share, and the owner must still see the thing (found again as the owner);
  below a folder of it, the path is resolved and must stay inside that folder, with nothing hidden. Any no is the
  same "isn't there". Never through a key.
- Who is signed in is kept in `<data>/config/sessions.json` (`sessions.rs`), so a restart signs nobody out: only the
  SHA-256 of each cookie, its person and its last day (30 days after its last use), encrypted when there is a key.
  Signing out ends that one; a new password ends the person's others. The account is looked up at every request.
- What a person may do (upload, download, sharing links, sharing with people, the Scratchpad, emptying the
  trash, the space of their home) is worked out at every request from the accounts (`Accounts::rights_of`)
  and checked where the request is handled in `api.rs` and `sharing.rs`; the page only hides what is off.
- A key for other programs (`Authorization: Bearer ffk_…`, kept as a SHA-256 in the accounts) is checked in
  one place, `http::handle`, by `keys::check` (the key, its last day, its person's account, the slow-down) and
  `keys::may_reach`: a list of the routes keys may reach (`LOOK`, `CHANGE`), so a new route is closed to keys until
  it is added there; a look-only key is refused every change. A session cookie sent with a key is not looked at.
- Searching inside files (`search.rs`) answers for one place of the person (`api::place`, as listing): the index
  only suggests files; each one is looked up again in that place, must be the same file, unchanged since it was
  read, and holds the words when read again, or it isn't shown. Hidden files and `.fileflop` are never read.
- Editors (`editors.rs`): an editor is in `<data>/editors/<name>/` when its `index.html` is there (an admin's own
  build), otherwise in the image's `FILEFLOP_EDITORS/<name>/` (`/usr/share/fileflop/editors`, read-only, made by
  `scripts/editors.sh` from the zips pinned in `editors.lock`; unset while developing, so only the stand-in and own
  builds are found). A big file may be there only as `<file>.br`: sent as it is to a browser that takes brotli, unpacked
  while sent to one that doesn't. The switch "Editing in the browser" (on the Features page, and on Previews and editors) refuses `/edit`, `/editors/` and
  `/api/edit…` (`control::editing_on`, `control::gate`).
  `/editors/<name>/` serves only regular files inside that one folder (links
  resolved, the editor's folder itself not a link, `..` and dot names refused), only to people signed in, each with
  its type, `nosniff`, and a policy that lets it reach only its own folder and be framed only by Fileflop. Its own
  rights are still those of the page: it runs at Fileflop's address, so the policy is a second fence, not the
  first. `<data>/editors` is one of Fileflop's own folders (`store::own_folders`): no place, section, mount, upload,
  move, zip or search reaches into it. Saving (`POST /api/edit/save`) goes through `api::place` like an upload (look
  only, the upload right, the space left, a size limit), writes into a hidden file beside the file
  (`.fileflop-saving-…`, never listed, zipped or read by anything else) and renames it over the file only when it is
  still the file that was opened (`stamp`); with `overwrite` or `replace` the old one goes to the trash first.
- Files shown in the browser are sent with a `sandbox` policy, and kinds a browser would run (HTML, SVG, scripts)
  as plain text.

## Where things are

| File | What it does |
|---|---|
| `crates/server/src/main.rs` | Starts the server, `--version`, `--health`, `--screenshot`; `with_meta`, the one way the notes of a place are changed |
| `crates/server/src/stop.rs` | Stopping well: SIGTERM and SIGINT write the pads that hold unwritten typing, then the server ends |
| `crates/server/src/newer.rs` | Looking once a day for a newer version of Fileflop in the public registry (switched off on the Features page) |
| `crates/server/src/http.rs` | The web server: who a request comes from, the page's files, sign-in through a provider, handing on requests |
| `crates/server/src/door.rs` | Keeping the 16 workers free: one thread takes every request and answers the health check; a request whose body is still coming, and a long answer (a file, a zip, a preview), get threads of their own, limited in all and per person or address. A panic in a request ends only that request (`http::guarded`, `http::Lock`) |
| `crates/server/src/sessions.rs` | Who is signed in, kept across restarts |
| `crates/server/src/api.rs` | Everything under `/api`: listing, files, changes, uploads, settings, people and places |
| `crates/server/src/download.rs` | Downloads got ready first (`/api/download`, `/api/ticket/...`): encrypted zips, one-time tickets; zips sent while they are made |
| `crates/server/src/live.rs` | The news for open pages (`/api/events`): who is told what changed, and watching open folders |
| `crates/server/src/pads.rs` | The Scratchpad on the server: pads on disk, open pads in memory, taking edits in order, history |
| `crates/shared/src/pad.rs` | The Scratchpad's messages, and how a page keeps its text in step (tested here, without a browser) |
| `crates/web/src/select.rs` | Selecting words to copy where text is shown to read (Markdown formatted, the compare view, a zip's names, the audit log's lines, locked values): pieces numbered in reading order, a drag across them, a double click for a word, a triple click for a piece, Ctrl/Cmd+C, Ctrl/Cmd+A, a right click's "Copy"; what is copied is made from the viewer's own text (`markdown::bits`: "- " before items, tabs between cells). Plain text, code and read-only pads are read-only `TextEdit`s; single values are egui labels with `.selectable(true)` |
| `crates/web/src/find.rs` | Finding words in a text file, for the viewer and the text editor: the matcher (in characters, capitals or not), the bar, the marks behind the text, the keys (`start.js` keeps the browser's own find shut while it is there) |
| `crates/web/src/pads.rs` | The Scratchpad's page: the list, removed pads, the editor with line numbers and find, the history |
| `crates/server/src/pad_share.rs`, `crates/web/src/pad_share.rs` | Sharing a pad with people and groups: who may reach a pad (`access`, at every pad request: its owner, or a share to them or to a group they are in now; anyone else is told it isn't there), who hears its edits, the shares (kept in the accounts, `pad_shares`), leaving one; the share dialog and the marks on the page |
| `crates/web/src/pad_paste.rs` | A picture pasted or a file dropped into a pad: uploaded into "Scratchpad" of the person's own files (`/api/upload?into=scratchpad`), its place put in the pad at the cursor; the paste is caught in `static/start.js` |
| `crates/server/src/store.rs` | Where things are kept under `FILEFLOP_DATA`; Fileflop's own small JSON files (`own_json`, `change_own_json`: one that is there and can't be read is never written over) and the lock per file (`lock_file`) |
| `crates/server/src/accounts.rs` | People, groups, shared sections, mounts; who sees which section, what each person may do (`rights_of`); passwords (argon2); finding the account of someone the provider or the directory vouches for, and joining the two into one account when that is on (`user_for_identity_joined`, `user_for_ldap_joined`) |
| `crates/server/src/oidc.rs` | Sign-in through an OpenID Connect provider |
| `crates/server/src/sync.rs` | "Sync users now": the accounts of everyone the directory's groups let in (`ldap::everyone`, the same checks as sign-in), made as a first sign-in would; `FILEFLOP_LDAP_SYNC_HOURS` |
| `crates/server/src/homes.rs` | Where a person's "My files" are: Fileflop's own storage or a folder of a mounted source (`User::home_in`), the default for new users (`FILEFLOP_HOME_TEMPLATE`), the checks (`is_free`), and never writing under a mounted source that is away (`Reach`) |
| `crates/server/src/users.rs`, `crates/shared/src/users.rs` | The Users page's requests (`/api/users/…`) and their messages: the sync, a person's place, the default, the folder chooser of the mounted sources |
| `crates/server/src/ca.rs` | A CA certificate of one's own (`FILEFLOP_OIDC_CA_CERT`, `FILEFLOP_LDAP_CA_CERT`): reading it, only from inside the data folder, the TLS settings that trust it alone (sign-in) or besides the public CAs (`tls_config_with_public`, for the embedding server, `FILEFLOP_EMBEDDINGS_CA_CERT`, falling back to the sign-in files), and plain words for a certificate that is refused |
| `crates/server/src/ldap.rs` | Sign-in through an LDAP directory: its settings, search then bind, the "Test sign-in" button; the join with the provider's sign-in (`find_for_join`, asked without holding the accounts; tests give it a made-up directory) |
| `crates/server/src/ops.rs` | Copy, move, rename, trash and restore, zip and unzip (`unzip_protected`: locked zips, AES-256 and ZipCrypto; the password is checked on the first locked file before anything is written; the markers `ZIP_NEEDS_PASSWORD`/`ZIP_WRONG_PASSWORD` of `shared/api.rs` come with status 422 and open the page's `Dialog::ZipPassword`; `Op::Unzip`'s `Secret` never shows in `{:?}`; tests: `unzip_password_tests.rs`) |
| `crates/server/src/converted.rs`, `crates/web/src/as_pdf.rs` | What LibreOffice makes of a file (plan 054): a PDF of all the pages of an Apple file (`GET /api/as-pdf`, `&ask=1` for where it is; in `api.rs`) and a `.pptx` of an `.odp` for DeckCraft (`GET /api/edit/made`, in `editors.rs`). Made in the background, two at a time, sources up to 200 MB, two minutes at most; kept in `<data>/cache/made` under a SHA-256 of the file's place, time, size and kind, sealed with a key, the oldest used going above 200 files or 1 GB, and forgotten with the file (`thumbs::forget`). The page's viewer asks for the PDF and offers "Open all pages" once it is there. Tests: `converted.rs` (a stand-in `soffice` script) and `crates/server/tests/as_pdf.rs` (the server program with that stand-in on its `PATH`) |
| `crates/server/src/thumbs.rs` | Thumbnails and previews (the Previews and editors page), with the helper programs; the picture an office file carries of itself (`carried_picture`) when LibreOffice can't draw it |
| `crates/server/src/share.rs` | Sharing links (`/s/...`) |
| `crates/server/src/upload_pieces.rs`, `crates/shared/src/pieces.rs` | Uploads in pieces (plan 051): files bigger than 32 MB go up in pieces of 16 MB (`/api/upload/start`, `piece`, `finish`, `drop`) and go on where they stopped. The bytes wait in `<data>/parts/<person>/<id>` with a note beside it, outside every place; checked like an upload at the start and again at the finish; one piece at a time per upload (`Turn`); encrypted only when whole; cleaned up after three days untouched. `Pieces` (shared) is what the page sends next, tested without a browser |
| `crates/web/src/media.rs`, `crates/web/static/start.js` ("fileflopMedia…") | Videos, sound and PDFs in the viewer (plan 055): the browser's `<video>`, `<audio>` or `<iframe>` laid over the canvas where the viewer's content is. The viewer claims the place each frame; `media_frame` puts the element there (`place`: hidden under dialogs, menus and files dragged in, smaller for toasts and cards), removes it when nothing claims it, and takes the browser's news (can't play, ended, Esc). Subtitles beside a video are read as text and given as cues (`parse_subtitles`). `show_pdf(url)` shows any PDF of Fileflop's own routes. The picture program draws what is around it with `FILEFLOP_SHOT_MEDIA` |
| `crates/server/src/playable.rs`, `crates/shared/src/playable.rs` | Playable copies (plan 055): `/api/playable` (GET how it stands, POST make it) and `/api/playable/file`, checked like every file route; ffmpeg makes an MP4 in `<data>/cache/playable`, named from the original's real path, time and size; one at a time, `SOURCE_MOST`, `TIME_MOST`, `KEEP_MOST`. A PDF answer (`api::send_inline_from`) may be framed by the page itself (`X-Frame-Options: SAMEORIGIN`, `frame-ancestors 'self'`); every other answer says `DENY` (`http::hardened`) |
| `crates/server/src/parts.rs` | Files on their way out: their length, the part asked for (`Range`, with an `ETag` so a part always fits the rest), and the connection ended when a file turns out shorter than said. A download in parts is written in the log, and counted, once |
| `crates/server/src/comments.rs`, `crates/shared/src/comments.rs`, `crates/web/src/comments.rs` | Comments on files and folders: kept beside the notes, who may read and write them, following moves and the trash; the Comments tab and the count marks |
| `crates/server/src/mail.rs`, `crates/web/src/panel/mail.rs` | E-mail: the mail server's settings, the queue and its one sending thread, who gets which mail, the test mail, the mail log (`log/mail.jsonl`); the control panel's E-mail page. The picture program's server never sends mail |
| `crates/server/src/collections.rs`, `crates/shared/src/collections.rs`, `crates/web/src/collections.rs` | Collections: each person's own named sets of things from any of their places, kept in their home; following files of the home; every thing found again in its own place when shown or read (a shown collection reads its things as the place `collection:<id>`, path `/<thing>` or `/<thing>/<below>`: `collections::reach`); the side-list block, the dialogs, the details |
| `crates/server/src/collection_share.rs` | Sharing a collection with people and groups, to look at only (`Accounts::collection_shares`). `lender` says at every request whether someone else's collection reaches this person (shared with them or a group they are in now and didn't leave, the owner's account works and may share, no key); `collections::reach` then finds the thing as the owner sees it now, and below it only inside it after links, nothing hidden; `collections::thing_at` gives such a read a place of its own whose top is the thing (`api::Place::lent`): no writing, no names of who made it (`detail`), no "who has it open" (`opens.rs`), zips without hidden files, reads logged under the reader's name (`noted`). Changes go only through `/api/collection` (`Share`, `Leave`); everything else names a place (`api::place`), which a collection never is. Whole-server test: `collections_are_shared_only_with_whom_they_are_given` |
| `crates/server/src/control.rs`, `crates/web/src/panel/features.rs`, `looks.rs`, `links.rs` | The control panel's own (plan 022): switches for whole features, checked on the server for everyone (`gate`, `comments_on`, `links_on`); this Fileflop's name, picture (`config/picture.png`, a PNG made by Fileflop from what was given) and default theme, the only things given before signing in (in `GET /api/state`, and `/api/looks/picture`); every sharing link of everyone (`GET /api/links/all`), named by an id made from the token, never the token |
| `crates/server/src/fields.rs`, `crates/shared/src/fields.rs`, `crates/web/src/fields.rs`, `crates/web/src/panel/field_sets.rs` | Fields of one's own on files: the sets (kept in the server's settings, admins only), the checks of every value by kind, values kept with the file's notes (`Meta::fields`, changed only by `Op::Fields`) and following moves and the trash, removing a set's values from every place; the details panel's fields and "Add details", field columns, searching `name:value`; the control panel's page |
| `crates/server/src/search.rs`, `crates/shared/src/search.rs`, `crates/web/src/inside.rs`, `crates/web/src/panel/search.rs` | Searching inside files: the index (words in memory; which files were read, and the text of PDFs and office files, in `<data>/index`), its thread, following the hub's changed folders and a look through everything every ten minutes; answering one place of a person, each file found looked up again there (`Place::find`) and read again; the found lines on the page; the control panel's Searching page |
| `crates/server/src/meaning.rs`, `crates/web/src/panel/meaning.rs`, `crates/web/src/pad_find.rs` | Search by meaning: the embedding server's settings (kept with the accounts, as mail's), its one thread, what it keeps in `<data>/index/meaning` (numbers by the hash of a text, never the text), and answering: every file goes through `search::seen_text` (the person's place, unchanged since it was read), every pad through `pad_share`. Errors are said in words made here: the embedding server's own may repeat the key or a text. The page asks twice, so the words' results never wait. Tests (`meaning_tests.rs`) have a made-up embedding server; the field above the list of pads |
| `crates/server/src/starred.rs`, `crates/web/src/starred.rs` | The Starred page across places: `GET /api/starred` reads each place's stars on a thread of its own with a time limit, finds each one again there as the person (`Place::find`), and names places that are away; on the page, rows of other places (paths under `ELSEWHERE`) are read through their own place (`read_at`), unstarred there (`Op::Unstar`) and changed only in their folder |
| `crates/server/src/sharing.rs` | Sharing a folder with other people: giving, ending, following a rename or the trash |
| `crates/server/src/keys.rs`, `crates/web/src/panel/keys.rs` | Keys for other programs: making, ending, checking a request's key, the routes keys may reach; the Settings card and the Keys page. For scripts: `docs/API.md` |
| `crates/server/src/mcp.rs`, `tickets.rs` | Agents: `POST /mcp` (Model Context Protocol, with and without the greeting), with a key only; `PUT /mcp/upload` and `GET /mcp/download` for bigger files, with a one-time ticket only. `Reach` says what the key sees and where it may write (the deepest part named counts), and every tool goes through it and then through the page's own code. Tests: `tests/keys.rs`, against the real server program |
| `crates/server/src/mcp_crafts.rs`, `mcp_craft_lists.rs`, `mcp_craft_run.rs` | Agents work inside documents (plan 061) with the crafts' own command-line programs, which speak the same protocol over their input and output. `mcp_crafts.rs`: the three tools, every call checked before anything starts, the copy in and `editors::put_made` out. `mcp_craft_lists.rs`: what is offered of each craft, tool by tool and argument by argument (anything else is refused), and what is closed and why. `mcp_craft_run.rs`: one run (scratch folder in the system's temporary folder, empty environment, time and output limits, always killed), and how many at once. What the crafts say of their tools is kept in `tests/crafts/*.json`: taking in a new version (`crafts.lock`, `scripts/crafts.sh`) means writing those anew, and a test then names every tool and argument that is new. The stand-in for tests is `tests/crafts/stand_in.rs` (`fileflop --samplecraft`, debug builds only); `FILEFLOP_TEST_CRAFT_SECONDS` shortens the time limit there |
| `crates/server/src/mcp_more.rs` | More of its tools: folders, names, moving, copying, details, the text of documents, comments, tags, fields. Checked here because the page's code can't know a key's limits: a folder that is moved or copied holds no part the key may only read, and a copy brings in nothing through a link that the key doesn't see |
| `crates/shared/src/words.rs`, `crates/web/src/lang.rs`, `crates/web/lang/`, `crates/web/src/panel/languages.rs` | Languages (plan 043): `t`, `tf` (named holes), `tn` (one or many), `tl` (a text kept to be shown later with `look`); English is the key and the fallback. The tables are `crates/web/lang/<part>.json` (English, then nl, de, fr, es), read into the page; the first part holding a key wins. `GLOSSARY.md` says which word is used for what. The test `every_text_on_the_page_is_translated` reads every `t("…")` in the web and shared code and fails on a missing, empty or differently-holed translation; another checks the fonts hold every letter. The server installs no table, so it stays English. The available languages and the default are kept with the accounts (`FILEFLOP_LANGUAGES`, `FILEFLOP_LANGUAGE`), given before sign-in in `GET /api/state`; a person's choice is `Prefs::lang`. How to wrap a file: the top of `lang.rs` |
| `crates/web/lang/shared.json`, `crates/server/src/words_tests.rs`, `crates/shared/tests/words_shown.rs` | The words the shared code makes for the page (plan 044): kinds and sizes (`model.rs`), the log's sentences and its kinds, mail kinds, a mount's kind (`api.rs`), fields' kinds and yes/no (`fields.rs`), the directory's report (`users.rs`), the environment's locks (`env.rs`), and the checks the page runs itself. The server calls the same functions without a table, so its log, mails and answers stay English (`words_tests.rs` checks, and that the server never installs one). What is kept, sent or compared is never translated: `pad::GONE`, `BEHIND`, `READ_ONLY` are compared with the server's answer and stay plain; `SIDE_ROWS`' names, `pad::OWNERS_ONLY` and `collections::LOOK_ONLY` are `tl` (English as kept, `look` where shown); `words_shown.rs` checks it with German shown |
| `crates/server/src/env.rs`, `crates/shared/src/env.rs` | Settings from the environment: reading them at the start with the control panel's checks, what is locked, what is written |
| `crates/server/src/opens.rs` | Who has which file open now, in memory: `POST /api/open` from a page or editor every 20 seconds (`start.js`, `edit.js`), gone after 100 seconds of silence; shown by `crates/web/src/opens.rs` |
| `crates/server/src/authors.rs` | Who made and who last changed each file, kept per place (`authors.json`), following renames, moves and the trash; what `/api/detail` says of it, and `/api/list/about` for a whole folder (the list's columns Created, Created by, Changed by) |
| `crates/shared/src/columns.rs`, `crates/web/src/listcols.rs` | The list's columns beside the name: the widths people pull (list columns, the columns view, the details panel) and their limits, which a narrow window leaves out, the heads' lines to pull, the cells, and what `/api/list/about` answers |
| `crates/shared/src/start.rs`, `crates/web/src/panel/starts.rs` | The admin's defaults of how files are shown, and the rule for who follows them (`Prefs::own`); the rows of the side list are one group each (`row:<id>`, `Start::side_hidden`, `Prefs::side_hidden`) |
| `crates/server/src/export.rs`, `crates/web/src/panel/export.rs` | Export settings: `GET /api/export/env` and `/api/export/json` (admins only, one log line each), made from the export's own structs filled field by field, never a secret; the env file is read back by `env.rs` in `export_tests.rs` |
| `crates/server/src/log.rs` | The activity log (what is written, never secrets; reading it, where `who_name` and `to_name` are worked out from the accounts of now and never written), and the wait after too many wrong passwords |
| `crates/server/src/nfs.rs` | NFS mounts Fileflop connects itself |
| `crates/server/src/remote.rs`, `ftp.rs`, `s3.rs`, `smb.rs` | External storage the server speaks to itself (`/api/remote/…`, the page's remote view): one set of operations (list, fetch, send, new folder, rename or move, remove) over an FTP server (suppaftp), an S3 bucket (its own Signature V4 signer over ureq; folders are key prefixes, a folder renamed is copied file by file) and an SMB 2/3 share (the `smb` crate, blocking); the name and path rules they share. Each connects, does its one thing and closes; errors are fixed sentences, never a secret or what a server said |
| `crates/server/src/mount_edit.rs`, `crates/web/src/panel/mount_form.rs` | The form of external storage (plan 048), new and edited: `connection` checks where it is for adding (`AdminOp::AddMount`), editing (`AdminOp::EditMount`, which keeps the id, who sees it, the kind and encryption; an empty password or secret key keeps the kept one; homes put in a folder that moves follow it, `homes::settle`) and "Try it" (`POST /api/mount-try`, which lists the top folder and changes nothing; a member's try connects only outside the network). `may_edit`: not the environment's; an admin storage for everyone or groups and their own, someone's own only they (a member while members may add storage); only then does `MountView::form` (never a secret) go to the page. Whole-server test: `external_storage_is_changed_in_place` (against the FTP stand-in of `ftp.rs`'s tests, `ftp::tests::StandIn`) |
| `crates/server/src/sealed.rs` | Files encrypted by Fileflop itself (plan 030; for people: `docs/ENCRYPTION.md`): the key from `FILEFLOP_ENCRYPTION_KEY_FILE` (in `App::keys`, never in the data folder; its mark in `config/encryption.json`), the format, sealing while a body arrives and opening while a file is sent, `fileflop --decrypt`. Used by FTP, S3 and SMB storage where `Mount::encrypt` is on: `remote.rs` shows a stored `name.ffenc` as `name` and finds it again; sealed files are only opened where an admin or the environment switched it on (`Mount::sealed`). A test holds the format's bytes, made by another program too: it changes only when the format does Folders on the disk (step 2): `model::set_sealed_roots` (said by `Accounts::sync_sealed_roots`) names the folders where sealed files are known; `model::is_sealed_name`/`shown_name`/`rel`/`Entry::from_path` and `share::inside` map names in one spot each; content goes through `sealed::open_any` (read, seekable) and `sealed::target`/`create`/`write` (write); `ops.rs` seals or opens files on their way between places (`arriving_name`, `sealed::copy_one`). What Fileflop keeps itself (step 3): `sealed::own_read`/`own_text`/`own_bytes`/`own_write`, told apart by how a file starts, used by `store.rs`, `accounts.rs` (`load_checked`), `comments.rs`, `collections.rs`, `pads.rs`, `search.rs`, `thumbs.rs`, and by `Meta` through `meta::set_own_io`. Tests: `sealed_tests.rs`. |
| `crates/server/src/usage.rs`, `crates/web/src/charts.rs` | What takes the room (plan 047): one thread counts people's own files (Fileflop's own storage and mounted folders of this computer, not network folders or remote storage), the shared sections and their trash, by kind (`UsageKind::of_name`), person and place, 20 s after the start, every 6 hours and on "Count again"; each place within `MOST_NAMES` and `PLACE_TIME` (else `cut`); kept in memory and handed out by `GET /api/admin/usage`, `POST /api/admin/usage/count` (admins, not keys). The page's donut with its legend, the slices' maths (`fold`, `sweeps`, `percents`) and theme-only colours (`series`); drawn on the Overview (`panel/overview.rs`, `usage_card`). `FILEFLOP_SHOT_USAGE` gives made-up figures |
| `crates/server/src/room.rs` | Storage quotas (plan 038): what a place holds (`used`), counted on the request within the old limits, else in a thread of its own with no limit (`queue`), kept up by `came_in`/`went_out`/`changed` and counted again now and then; while a big place isn't counted, nothing is refused. The disk of a place, asked with a time limit and kept 30 s (`disk`). The quotas themselves: `api::quota_of` (`Accounts::space_of`, `Section::quota_mb`), checked by `api::room_left`, `room_for_upload`, `fits`, `fits_paths` at every way in; `GET /api/room` (`api::room`). Whole-server tests: `room_tests.rs` |
| `crates/server/src/convert.rs` | Encryption for what is already there (plan 030, step 4): the check of every place, "Encrypt what is here now", "Decrypt everything here" and the move to a new key, one piece of work at a time in its own thread; the Encryption page's `GET /api/encryption` and `AdminOp::Encryption`. Types: `crates/shared/src/encryption.rs`; page: `crates/web/src/panel/encryption.rs`. |
| `crates/server/src/demo.rs` | The sample files offered on the first start |
| `crates/server/src/editors.rs`, `crates/server/src/editor_names.rs`, `crates/server/edit/`, `crates/web/src/editors.rs`, `crates/web/src/panel/editors.rs` | "Edit in …": the editors Fileflop knows (`editor_names.rs`, the one table of their names and endings, tested against `fileflop_shared::endings`), serving `/editors/<name>/`, the page `/edit` (`edit/edit.html`, `.js`, `.css`: the bar, the messages with the editor in its frame, the questions when saving), `GET /api/edit` and `POST /api/edit/save`; the menu row and the details button; the editors' cards of the control panel's Previews and editors page; `editors.lock` and `scripts/editors.sh`: the four editors put in the image (plan 026). Tested with a stand-in editor (`crates/server/tests/editor/samplecraft`, known only to debug builds and tests) |
| `crates/server/src/picture.rs` | `--screenshot`: the private server a picture is taken of |
| `crates/server/src/tests.rs` | Tests of what touches files, and of the whole server |
| `crates/server/src/forgood_tests.rs` | Tests of deleting for good at once, without the trash |
| `crates/server/src/notes_tests.rs`, `ops_tests.rs`, `crates/server/tests/stop.rs` | Tests of Fileflop's own files that can't be read or saved, of the lock per place, of names taken meanwhile and renames that only change capitals, and of stopping the server program |
| `crates/shared/src/api.rs` | The messages between page and server |
| `crates/shared/src/endings.rs` | The table of endings (plan 042): per ending its kind, how a picture of it is made, how its words are read for search, which editor opens it and how it is handed to it (`Handed`: as it is, under a `.pptx` name, or made into one by LibreOffice, plan 054), whether all its pages are shown as a PDF (`as_pdf`), whether it is looked at as text, and the type a browser is told. Thumbnails (`thumbs.rs`), search (`reader_of`, its notes), the type of files opened in a tab (`api::shown_type`), the viewer's buttons and the control panel read it. Tests hold it to `model::kind_of` (read from its source) and to `editor_names.rs` |
| `crates/shared/src/opening.rs`, `crates/web/src/row_acts.rs` | How a thing opens (plan 035): one rule (`opening`: folder, look, edit, download; `in_tab`: whether "Open in a new tab" is offered) for the list, tiles, columns, menus, the details panel, Starred, collections and the viewer; the small buttons at the end of a row (look, edit, download, share link, star; faint at rest), and the quick share: one click makes a sharing link for `ServerSettings::link_days` (`FILEFLOP_LINK_DAYS`) or takes the one that works, and copies it |
| `crates/shared/src/model.rs`, `meta.rs` | Files and their kinds, sorting (by name with `NaturalKey`, worked out once per name; tested against the comparison `natural_cmp`), wording; notes about files, choices, settings |
| `crates/shared/src/stl.rs`, `logo.rs` | 3D models drawn without a graphics card; Fileflop's own gradient |
| `assets/brand/`, `crates/web/src/brand.rs` | The logo: a tile for each theme, and the earlier icon for a browser tab (`favicon.*`, the choice "folder") |
| `crates/server/src/tab_icon.rs`, `assets/brand/tab/` | The browser tab's icon (plan 050): `/favicon.svg` and `/favicon.ico` for anyone, as chosen on Branding or by `FILEFLOP_TAB_ICON` (`control::tab_icon`; `ServerSettings::tab_icon`, `Looks::tab_icon`); five minutes' cache and an ETag of the choice, and the page (`net::tab_icon`) and `/edit` put the choice in the address. The four drawn icons (SVG, ICO of 16, 32 and 48, a 64-pixel PNG for the panel) are made from one plan on a grid of 16 by the ignored test `draw_the_tab_icons` (`FILEFLOP_TAB_PREVIEW=<folder>` also writes them enlarged pixel by pixel); `the_kept_tab_icons_are_the_drawn_ones` fails when they differ |
| `crates/web/src/lib.rs` | Starts the page in the browser |
| `crates/web/src/app.rs` | The page's state and what happens on a click. What is asked again after what: a change the server tells of (`/api/events`), the tab coming to the front, or a change made here reads the folder shown again (`ask_again`); a star, tag, rating, field or link only brings the notes, which come with the answer (`op`). The index of the whole place (`/api/index`) is asked for only while something shown needs it (`index_wanted`: Photos, Recent, Search, Starred, Shared by me, "Move to…", and the side list's folder tree and numbers), and then again only when it is behind: at once on a page built from it, otherwise a few seconds after a change and at most every half minute; and every five minutes while it is needed, for changes nobody told of (`keep_index`). Thumbnails (`Thumbs`): only rows drawn in the last frame wish for one, the newest wishes first, at most four on their way |
| `crates/web/src/tracked.rs` | A value that counts its changes (the list, the selection, the index, the notes, the folder tree): what is worked out from it (`selected`, `index_numbers`, `tree_rows`, the trash's order, the links' files) is worked out again only when it changed, so no frame grows with the number of files |
| `crates/web/src/pixels.rs` | Thumbnails and previews read into pixels by their content type (PNG, or JPEG): in the browser by its own decoder (`fileflopDecode` in `start.js`, `createImageBitmap`), else here |
| `crates/web/src/measure.rs` | Measuring the page natively (ignored tests, run by hand in release mode): how long a frame takes with 10,000 and 20,000 files, and which requests and bytes opening a folder, starring a file and coming back to the tab cost against a running Fileflop |
| `crates/web/src/net.rs` | Requests to the server, downloads, choosing files (in the browser; and plainly, for pictures) |
| `crates/web/src/address.rs` | Every place's address after `#` (plan 052): `to_address`/`from_address` (read strictly: unknown shapes, `..`, bad `%` codes and over-long ones lead to the top), which moves push and which replace (`step`), the page telling the browser once a frame (`address_frame`), back and forward (`popstate` in `static/start.js`, which also keeps the address in `sessionStorage` through a provider's sign-in), the tab's title, "Copy address". Switched off on the Features page or by `FILEFLOP_ADDRESSES=0` (`ServerSettings::addresses`, `control::addresses_on`; told to the page in `/api/state`, also before signing in): nothing is told the browser and an address opened is ignored. An address gives no right: the server checks as always |
| `crates/web/src/uploads.rs` | Uploads, a few files at a time with an XMLHttpRequest (`fileflopSend` in `start.js`) for their progress, and the card that shows it. What sends them (`Line`) lives outside the frames, so the next file starts as one arrives, also in a background tab; a folder dropped comes in parts as `start.js` reads it (`folder_drop_came`); the folder shown is read again every few seconds while files arrive. A big file goes in pieces (`Chain`, `step`, `heard`): it waits and goes on after a failure, and keeps its place in `Line` until it is finished |
| `crates/web/src/picture.rs` | Draws the page in a window and saves it as a PNG (`--screenshot`) |
| `crates/web/src/room.rs` | The foot of the side list: a drawn ring and one line for how full the place shown is (its quota, else its disk) and a drawn lock for whether new files there are encrypted, from `GET /api/room`, asked when the place changes and a moment after files changed. `FILEFLOP_SHOT_ROOM` makes up figures for pictures |
| `crates/web/src/panel/quota.rs` | The quota cards of the control panel: everyone's own files (Users) and a shared section's (its page) |
| `crates/web/src/views.rs` | The main screen: side list, top bar, tiles and rows, details panel |
| `crates/web/src/compare.rs` | Two text files side by side, with the lines that differ marked |
| `crates/web/src/scene.rs` | The painted hills behind the sign-in screen and the files, drawn from the theme's colours |
| `crates/web/src/list_rows.rs` | A list typed one entry at a time (plan 049): a field with Add, a row per entry with its remove, a pasted list of many lines taken as rows (`Event::Paste` read before the one-line field flattens it), doubles left out, a filter from 21 rows, "Remove all" after a question. How a paste is cut and how the rows go back to the stored text (OIDC groups with commas, LDAP groups as `ldap::member_groups` reads them) are tested there. Used by "Who may sign in" (`panel/access.rs`) |
| `crates/web/src/side_rows.rs` | The card "Side list" (control panel's View defaults, and My settings): which rows the side list shows, the hidden ones with a way to open them |
| `crates/web/src/places.rs`, `crates/shared/src/order.rs` | The side list's places in each person's own order (`Prefs::side_order`): dragging a row, its menu, starting in the first place; the page for someone with no place |
| `crates/web/src/columns.rs` | The files as columns: one per folder from the top down to the one shown (whose column is the page's own list); the earlier folders' listings, asked with `/api/list` (without the page's name, so the folder watched for the page stays the shown one) and asked again whenever the page reads again |
| `crates/web/src/shaped.rs`, `view_table.rs`, `view_tree.rs`, `view_mail.rs` | Files shown in a shape of their own in the viewer (plan 056), with "Table/Tree/Mail \| Text" at the top: `shaped::shape_of` says which, `Viewer::shaped` holds it, asked for once the text is there (`/api/text?tabs=1`, or `/api/mail-file`). `view_table`: CSV/TSV read by hand (quotes, line breaks in quotes, ragged rows; at most 300 columns, 200,000 rows), sorting and filtering. `view_tree`: JSON, YAML, TOML, XML (roxmltree) into one flat list, keys in their order, depth 200 and 300,000 nodes at most, read without recursion on the page's side; a file that can't be read gives its line and column. `view_mail`: the head, attachments ("Save here", Download) and the text |
| `crates/server/src/mail_file.rs`, `crates/shared/src/mailfile.rs` | Mail files (`.eml`, plan 056): read by hand and bounded (50 MB, 500 parts, nesting 20, text 300,000 bytes); RFC 2047 words, quoted-printable, base64, UTF-8/ISO-8859-1/-15/windows-1252; HTML made into text, never shown. `GET /api/mail-file` (what the page shows), `GET /api/mail-file/part` (an attachment, needs the download right, sent as a download), `POST /api/mail-file/save` (an attachment saved next to the mail like an upload: its name cleaned, upload right, quota). Whole-server test: `mail_files_hold` |
| `crates/server/src/tarball.rs`, `crates/shared/src/archive.rs` | Tar files (plain, gzip, bzip2) and single packed files (plan 056; not xz: lzma-rs holds a whole block in memory, so it can't be bounded): `archive::packed_of` knows them by the whole name; the tar headers are read by hand so every size is bounded, and all reading stops past a number of bytes or a time. `/api/zip` lists them and `Op::Unzip` unpacks them with `ops::unpack_limit`, `MOST_ENTRIES` and `MOST_DEPTH`; links, devices, absolute names, `..` and Fileflop's own names are never made; on any failure the new folder goes. Tests in the file, whole-server: `tars_hold` |
| `crates/web/src/markdown.rs`, `crates/web/src/mdtools.rs`, `crates/web/src/syntax.rs`, `crates/web/src/textedit.rs` | Markdown read with pulldown-cmark into blocks and drawn formatted (links only http, https, mailto; HTML as text; pictures beside the file through `/api/preview`); colours for code and data, checking and tidying JSON and XML; the page's own editor for text and code files (`GET /api/text/open`, `POST /api/text/save` in `crates/server/src/editors.rs`: the whole file with its stamp, saved beside it and renamed over it, refused when it changed unless overwriting, at most 2 MB, only in places the person can edit) |
| `crates/web/src/pages.rs` | Shared by me (folders and sharing links), sharing with people, trash, settings (a person's own), one file, dialogs |
| `crates/web/src/admin.rs` | Signing in, looking into an FTP mount |
| `crates/web/src/panel/mod.rs` | The control panel for admins: its frame, the pages in their groups (`GROUPS`), "Find a setting", and which page is shown |
| `crates/web/src/panel/*.rs` | One page each: `people.rs` (Users; with `users.rs`: the sync, where people's files are), `groups.rs` (groups, and the rights of people and groups), `sign_in.rs` (OpenID Connect and LDAP; with `access.rs`: the login screen and who may sign in), `sections.rs` (shared sections and mounts, each list with a page of its own and a "New …" form; who sees a place is kept as typed in `groups.rs`'s `AccessDraft`; a member's mounts in Settings too), `files.rs` (Previews and editors: thumbnails, with the editors' cards of `editors.rs`), `field_sets.rs` (fields on files), `mail.rs` (e-mail), `log.rs` (the audit log, searched on the server with `q`; a person's own sign-ins in Settings) |
| `crates/web/src/widgets.rs`, `theme.rs`, `themes.rs`, `icons.rs` | Drawing: controls, colours and sizes, the 15 extra themes, icons. The control panel's tables: `fit_table` (which columns fit, the rest go under the name), `table_head`, `list_row`, `row_action` and `revoke_step`; a view of one thing: `view_head` (back link, title, pencil, line) and `view_end` (its Remove) |
| `crates/web/static/` | `index.html` and `start.js`, which load the page (and send uploads, ask before leaving during one, and read pictures with the browser's decoder) |
| `Dockerfile`, `scripts/release.sh`, `scripts/web.sh` | The image, its release, the page for local runs |
| `deploy/` | Examples: Docker Compose and Kubernetes |

## The page on GitHub Pages

`docs/index.html` is the tour at pezzking.github.io/fileflop (GitHub Pages, from `main`, folder `/docs`), with its
pictures in `docs/images/`. The pictures are made with `fileflop --screenshot` from the made-up sample files, at
`FILEFLOP_SHOT_SIZE=1440x820` (the top one 1440x560), and scaled to 1800 wide with `sips -Z 1800`. Take them again
when a screen they show changes.

The video at the top (`docs/video/fileflop.mp4`, with `poster.jpg`) is stills with a caption each, put together by
`scripts/tour-video.py <stills> <mp4> <poster> assets/fonts <icon>` (it needs Python with Pillow, and ffmpeg). The
stills are 1600x900 pictures from `fileflop --screenshot`, named as the script's list names them (`01.png` …).

The page's Kubernetes example names a release (`?ref=v<version>`): raise it with each release. Its Compose files
were started with `docker compose` and its `kustomization.yaml` rendered with `kubectl kustomize` before they went on
the page; do that again when they change.
