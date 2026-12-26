# Fileflop

<img src="docs/images/icon.png" alt="" width="96" align="right">

A short tour with pictures and tips: [edicorai.github.io/fileflop](https://edicorai.github.io/fileflop/).

![A folder of pictures shown as tiles, one selected, with its details](docs/images/files.png)

A file manager you run as a Docker image and open in the browser: folders shown as a list, tiles or columns, with
thumbnails (pictures, 3D models, and with the helper programs in the image also videos, PDFs and office
documents; without LibreOffice, office files that carry a small picture of themselves, as OpenDocument and Apple's files do, show that), previews, search by name, tag and the words inside files, stars, tags and notes, a rating of one to five, fields of your own, a trash, zip and
unzip (a zip unpacks to at most 200 times its size, or 64 MB for a small one, and 100,000 files, never filling the disk; a zip with a password, AES-256 or the older ZipCrypto, asks for it in a small dialog, and a wrong one leaves nothing behind), uploads and downloads, sharing links, sharing a folder with other people here, comments, and collections.

**Sharing a folder with people.** Right-click a folder in My files (or use the details panel) and choose "Share with
people…": pick who (people, or groups, listed first), and whether they can view or also edit. They find it in their sidebar under
"Shared with me", with your name beside it; they see only that folder, never what is above or beside it, and links
inside it that lead out of it are not followed. What they remove goes to your trash, and only you can put it back
or empty it. They can't share it on or make sharing links from it. "Shared by me" in the sidebar shows the
folders you share (each with "End it") and your sharing links (each with "Revoke"); both work at once. Renaming or moving the folder
keeps it shared; putting it in the trash ends the sharing. When an account is disabled its shares sleep;
when it is removed they end.

**Opening a file.** A double-click (or Enter) shows pictures, videos, sound, PDFs, text, Markdown, 3D models, zip
and tar files in the page. Word, Excel and PowerPoint files open in their editor when one is set up. Programs, installers, disk
images and other archives (`exe`, `msi`, `apk`, `deb`, `dmg`, `iso`, `7z`, `rar`, `xz`, …) are downloaded at once; a file of no
known kind is shown when it is text and downloaded otherwise. Videos, sound and PDFs play and show inside Fileflop's
viewer, by the browser's own player and PDF viewer: space plays and pauses, F is the whole screen, subtitles
(`film.srt`, `film.vtt`, `film.en.srt`) beside a video are offered, the volume is remembered in the browser, and "Play
the folder" plays the folder's sound files one after the other. A file the browser can't play (`mkv`, `avi`, `wmv`, …)
can be downloaded, or the server makes a playable copy with ffmpeg (MP4, H.264 and AAC, at most 720p; one at a time,
originals up to 8 GB, at most an hour of work). Copies are kept in `/data/cache/playable` (20 GB at most, the oldest
go first, encrypted when the server has a key); the file itself is never changed, and none is made of an encrypted file. "Open in a new tab" is offered only for what a browser
shows itself. At the end of each row sit small buttons: look, edit, download, copy a sharing link, and the star; they
are faint until the pointer is on the row.

**Quick share.** The link button of a row (or "Copy a sharing link" in its menu, or the button above a file looked at)
makes a sharing link in one click and copies it; a link that works already is copied as it is. New links work for 30
days unless an admin chooses otherwise (control panel, Sharing links, or `FILEFLOP_LINK_DAYS`); the Share dialog
starts with that too.

**Addresses.** Every folder, file and screen has an address of its own (`https://files.example.com/#/files/…`): the
browser's back and forward work inside Fileflop, a reload stays where it was, and an address opened while signed out
leads there after signing in. "Copy address" (in a file's or folder's menu, and in the details panel) copies it to
send to a colleague. It is not a sharing link: it only works for someone who is signed in and may see that place.
An admin can switch addresses off (control panel, Features, or `FILEFLOP_ADDRESSES=0`): the page's address then stays
`/`, an address opened leads to the start, and "Copy address" is gone.

**Who made it, who changed it.** The details panel says when a file was made and changed, and by whom. Fileflop notes
this from version 0.5.0 on, for what goes through it; for older files, and for changes made outside Fileflop (on a network
share, say), it says "Not known".

**How files are shown at first.** In the control panel, "View defaults" sets for everyone whether the details panel is
shown, list, tiles or columns, the order, the list's columns, hidden files and the sidebar. People follow each default
until they change that setting themselves; "Use for everyone now" puts all on the defaults at once.

**Which rows the side list shows.** Under the places the side list has Photos, Recent, Starred, Shared by me, Trash,
Shared with me, Collections, the folders and the Scratchpad. In the control panel, "View defaults" has a card "Side list"
with a switch for each (all on at first). In My settings the same card lets a person choose for themselves: a row follows
the admin's default until that very row is switched, and "Back to the defaults" ends their own choices. A row can also
be hidden from its own menu ("Hide from the side list"). A hidden row is only hidden: its page works, and My settings
lists each hidden row with a button to open it. A feature an admin switched off (the Scratchpad) stays away whatever is
chosen. The person's own order of the rows is kept while rows are hidden.

**Who has it open.** A file someone else has open now carries a pencil (they edit it) or an eye (they look at it) in
the list, with their names on hover and in the details panel, and the editors say so too. Only people who may see the
file see this. It locks nothing: whoever saves last is asked which version to keep. Files on FTP, S3 and SMB storage,
downloads, sharing links and files opened outside Fileflop don't count.

**Comments.** The details panel has two tabs, Details and Comments. Comments are on one file or folder (or, with
nothing selected, the folder you are in); Ctrl+Enter (Cmd+Enter on a Mac) sends. Who can see the thing can read and
write them: in your own files only you; in a shared section or mount everyone who has it, also people who may only
look; in a folder shared with people, you and them. You can change or remove your own; an admin can remove any, and
so can you on your own files. They follow a rename or a move, wait while the thing is in the trash and come back
with it, and go when it is deleted for good; a copy starts without. A small bubble with a number beside a name shows
how many there are. They are plain text, up to 4000 characters, at most 500 on one thing, and they are kept in the
place's own `.fileflop` folder, so a folder the server can't write to can't take comments.

**Collections.** A collection is your own named set of files and folders from anywhere you can see: your files,
shared sections, mounts and folders shared with you. The files stay where they are. Make one with "New collection…"
under Collections in the side list; add to it with "Add to collection…" (right-click, the buttons above the files, or
the details panel) or by dragging things onto it in the side list. Opening one shows its things with where each one
is; "Go to its folder" takes you there, and "Take out of this collection" takes a thing out (the file stays). What is
in your own files follows a rename or a move, waits while it is in the trash, and goes when it is deleted for good.
Things elsewhere are looked at when you open the collection: what is gone, or no longer yours to see (a share that
ended), is left out and taken out. Nobody else sees your collections unless you share one. At most 200 collections,
5000 things in one, names up to 80 characters; they are kept in your home's `.fileflop` folder.

**Sharing a collection.** Right-click a collection, "Share with people…", and tick people and groups (at most 100;
it needs the right to share with people). They find it under Collections in their side list, marked with your name,
and can only look: open it, walk into its folders (never out of them), look at a file, see its details and download
it (with their own right to download). They never learn where a thing is kept, and nothing can be changed through it:
no rename, move, delete, upload, star, tag, comment, sharing link or editor save, nothing added or taken out. Hidden
files and links that lead out of a shared folder are left out. It is checked at every request, as you see it now: what
you take out, or can no longer see yourself (a section taken from you), is gone for them at once; it ends when you
untick them, remove the collection, lose the right to share or your account is switched off, or they leave the group.
They can take it out of their list ("Remove from my list"). Keys and agents (`/mcp`) can't reach it. The activity log
notes sharing, ending and leaving, and what was looked at or downloaded through it, under the person's own name. When
mail is set up, people get a mail (the same choice as for a shared folder).

**Starred.** Starred shows what is starred in every place you can see now: your files, shared sections, mounts and
folders shared with you, each with where it is. A star belongs to its place, so in a shared section everyone who has it
sees the same stars, and only who may change it can put one on or take one off. Something starred in another place
than the one you are in can be looked at, downloaded, added to a collection and unstarred from Starred; to rename, move
or delete it, "Go to its folder" first. A place that can't be reached right now is named at the top instead.

**Fields on files.** An admin makes field sets in the control panel ("Fields on files"), say "Invoice" with a
number, a date, an amount, paid yes or no and a state from a list. A field set can be tied to file types (pdf): on those
files its fields show in the details panel by themselves; any other set is given to a file with "Add details", and
"Take off" takes it off again. A number must be a number, a date is written 2027-03-31, and a list value one of the
list; the server checks every value, and only who may change the file can fill them in. Values follow a rename or a
move, wait in the trash, and go when the file is deleted for good. In the search box, `number:2026-014` finds files
by a field (the field's name without spaces); the list can show up to three fields as columns. A field taken out of
a set is hidden, but files keep its values until the set itself is removed, which takes them off every file.

**Full-text search.** The search box also finds words inside files of the folder you are in (your files, a
shared section, a mount, a folder shared with you), with the line it found under the name. All the words must be in
the file; a word may be the start of a longer one. Plain text and code, PDFs (with Ghostscript), Word, Excel and PowerPoint files (and
OpenDocument) are read; the old or binary `.doc`, `.xls`, `.xlsb`, `.ppt`, `.pot`, `.pps`, `.rtf` and `.fodt` only with LibreOffice (in the full image); Apple's Pages, Numbers and Keynote files not. Hidden
files, the trash, NFS mounts, FTP servers, S3 buckets and SMB shares are not read. Each person finds only what they may see at that moment. The server keeps the
text in `/data/index` (only its own user can read it): at most 5 MB of text of one file, 500 MB in all, and a PDF or
office file that takes longer than a minute is left out. Changes made through Fileflop are found at once; changes made
by other programs when the folder is open in a page, or within ten minutes. An admin switches it off (which removes
the index) or rebuilds it in the control panel, Search. The field above the list of pads finds words anywhere
in your pads.

When the server cannot read a folder, it keeps its index entries and checks again on the next full scan.
The indexer checks up to 256 directory entries at a time and can read ahead up to 64 plain text files
of at most 64 KiB each. While someone is listing files, new search batches use a single reader. Document
conversions and index updates run one at a time.
Search still checks access and reads the file before showing a match. Index changes are saved after three
quiet seconds, with a checkpoint due after 30 seconds of continuous changes. A running scan finishes first.

**Search by meaning.** Off until an admin gives Fileflop an embedding server (control panel, Search, or
`FILEFLOP_EMBEDDINGS_…`): any that answers `/v1/embeddings` as OpenAI does, such as Text Embeddings Inference, Ollama
or vLLM. Search then also finds files and pads about the same thing in other words or another language: at most ten,
below the others and marked "By meaning". The text of files and pads, and what people search for, is sent to that
server; Fileflop keeps only numbers made from it (at most 256 MB, in `/data/index`). Encrypted places, and pads when the
server has an encryption key, are left out unless the admin ticks them. It needs full-text search. If a private CA made the
embedding server's certificate, give that CA's certificate (PEM, a file in `/data`; `FILEFLOP_EMBEDDINGS_CA_CERT`): the public CAs
stay trusted and it is added. With none set there, the CA files set for sign-in (`FILEFLOP_OIDC_CA_CERT`,
`FILEFLOP_LDAP_CA_CERT`) are used, so setting your company's CA once is enough. The page says which are trusted.

An embedding server of your own, beside Fileflop (made from the documentation of Text Embeddings Inference, not tried
by us; take the current version from its page, and the `cpu-arm64-` image on arm64):

```sh
docker network create fileflop      # and --network fileflop for Fileflop's own container
docker run -d --name embeddings --network fileflop -v embeddings:/data \
  ghcr.io/huggingface/text-embeddings-inference:cpu-1.10 --model-id intfloat/multilingual-e5-base
```

In Kubernetes, in Fileflop's namespace (it fetches the model at its first start; let nothing but Fileflop reach it):

```yaml
apiVersion: apps/v1
kind: Deployment
metadata: { name: embeddings }
spec:
  selector: { matchLabels: { app: embeddings } }
  template:
    metadata: { labels: { app: embeddings } }
    spec:
      containers:
        - name: embeddings
          image: ghcr.io/huggingface/text-embeddings-inference:cpu-1.10
          args: ["--model-id", "intfloat/multilingual-e5-base", "--port", "8080"]
          ports: [{ containerPort: 8080 }]
          readinessProbe: { httpGet: { path: /health, port: 8080 } }
          volumeMounts: [{ name: model, mountPath: /data }]
      volumes: [{ name: model, emptyDir: {} }]   # a volume claim keeps the model between starts
---
apiVersion: v1
kind: Service
metadata: { name: embeddings }
spec:
  selector: { app: embeddings }
  ports: [{ port: 80, targetPort: 8080 }]
```

Fileflop's environment, for both:

```
FILEFLOP_EMBEDDINGS_URL=http://embeddings
FILEFLOP_EMBEDDINGS_MODEL=intfloat/multilingual-e5-base
FILEFLOP_EMBEDDINGS_QUERY_PREFIX=query:
FILEFLOP_EMBEDDINGS_TEXT_PREFIX=passage:
```

**Editing office files and PDFs in the browser.** The image comes with four web editors: WordCraft 0.21.0 (`.docx`,
`.docm`, `.dotx`, `.dotm`, `.doc`, `.odt`, `.ott`, `.fodt`, `.rtf`), GridCraft 0.20.0 (`.xlsx`, `.xlsm`, `.xlsb`, `.xls`, `.ods`,
`.csv`, `.tsv`), DeckCraft 0.20.0 (`.pptx`, `.potx`, `.ppsx`, `.ppt`, `.pot`, `.pps`, `.pptm`, and `.odp` when LibreOffice
is there) and PdfCraft 0.23.2 (`.pdf`). DeckCraft is handed a `.pptm` as a `.pptx` (its macros don't run and aren't kept)
and an `.odp` as a `.pptx` that LibreOffice makes first; what it saves is a `.pptx` beside the file, which stays as it
was. Apple's `.pages`, `.numbers` and `.key` aren't edited: looked at, they show the picture of their first page and
"Open all pages", a PDF that LibreOffice makes of the whole file (made once, kept in Fileflop's own cache, at most two
at a time, for files up to 200 MB; without LibreOffice only the picture). An old `.doc`, `.xls` or `.ppt` saved
from an editor as the newer kind is kept as a `.docx`, `.xlsx` or `.pptx` beside it, and the old file stays as it was. Each as its own release publishes it and under its own licences (MIT or Apache 2.0, with the notices of
what they hold, in `/usr/share/doc/fileflop/editors/`). Files with their endings have "Edit in …" in their menu and in
the details panel, with nothing to set up, and the eye on such a file (or "Look at it", or Space) opens it there to look at (marked "Viewing":
nothing is saved until you press "Edit"); an admin switches it off on the control panel's Features page (or Previews and editors). To use
another build of an editor, an admin unpacks its web zip into `/data/editors/<its name>/`, so that its `index.html` is
right there; it is used instead of the one in the image, and the control panel's Previews and editors page says which is used. It opens in a tab of its
own, with a slim bar above it (the file, saved or not, "Back to Fileflop"). Saving there writes the file back in its
folder; when it was changed by someone else since it was opened, or a new name is taken, the page asks. The old
version goes to the trash. Saving needs the same right as uploading and counts towards the storage quota; a file in a
look-only place is kept as a copy in "Edited copies", in your own files (when you have them). **An editor runs at Fileflop's own address with
the rights of whoever uses it, so only put builds there that you trust**: whoever can write in `/data/editors` can act
as anyone who opens a file in it. Fileflop serves those files only to people signed in, never lists or searches them,
and keeps them away from the rest of the page as far as a browser allows. An editor is a big
download (a hundred megabytes and more), so its big files are packed: those in the image when it was built, an own
build's once, in the background, into `/data/cache/editors`. A browser then fetches about a quarter, once, and keeps it.

**Tables, data, mail and archives.** A CSV or TSV file opens as a table: click a heading to sort by it (numbers as
numbers), type in "Filter rows" to keep the rows that hold it, click a cell to copy it; a long file shows its first
200,000 rows. JSON (also `.jsonl`, `.geojson`), YAML, TOML and XML open as a tree you fold and unfold, with a filter;
a click on a name copies its path (`items[3].name`), a click on a value copies the value. A file that can't be read
shows its text, with where the reader stopped above it. A mail (`.eml`) shows who sent it, to whom, when, its subject
and its text; a mail written in HTML shows only its words, and nothing is fetched. Its attachments can be downloaded
or saved next to the mail. A tar file (`.tar`, `.tar.gz`, `.tgz`, `.tar.bz2`) or one file packed with
gzip or bzip2 is listed like a zip and has "Unpack here", with a zip's limits; links and names that would leave
the new folder are left out. Each of these has a switch at the top to see the file's text instead.

**Markdown and text files.** A Markdown file (`.md`) opens formatted: headings, lists and task lists, tables,
quotes, code, links and pictures from the same place; "Formatted | Text" at the top shows its text instead. HTML
written in it is shown as text, and only web and mail links open (in a new tab). Text and code files (`.txt`, `.md`,
`.json`, `.xml`, `.yaml`, `.toml`, `.ini`, `.log`, `.html`, `.css`, `.js`, `.py`, `.rs`, `.sql` and more) have "Edit": the
file opens in the page with line numbers and colours, Markdown with buttons for its marks (bold, lists, a table…) and its formatted preview beside it, the two scrolling together (in a narrow
window "Write | Preview"), and JSON and XML are checked as you type ("Not valid JSON: line 4…") and tidied with
"Format". Saving writes the file back; when someone changed it since you opened it, Fileflop says so and offers
"Reload" or "Overwrite" (which asks, and puts what was there in the trash). Closing with changes that aren't saved
asks first. Only in places you can edit, for files up to 2 MB; a file an office editor opens keeps "Edit in …"
(`.csv` and `.tsv` open in GridCraft). Looking at a text file and editing one, Ctrl+F (or the magnifier at the top)
finds words in it: every match is marked, Enter and Shift+Enter (or F3) go from one to the next, "Aa" matches
capitals. Markdown shown formatted switches to its text while you find.

The rating is set with the five circles in the details panel (a click on the current one takes it away). The Sort
menu sorts by it and can show only what is rated at least so much; in the search box, `rating:4` finds what is rated
four or more. For a folder, the details panel works out its size when you click "Work it out": links inside are not
followed, and after a few seconds it says "not known" with what it had counted so far.

In the list and on the tiles, a tick box adds one thing to the selection without changing the rest; the box in the
list's heading selects everything or nothing. The buttons above the files choose the list's columns (size, type,
ending, rating, changed, created, created by, changed by, tags, fields of one's own; kept for each person; a narrow window
still leaves some out) and read the folder again. Pull the line between two column heads to make the column at its
right wider or narrower (the name takes the rest; a double click puts it back). The columns view's columns and the
details panel's left edge are pulled the same way, and each person keeps their widths. "Created by" and "Changed by"
name only what went through Fileflop; "Created" is when it was put in through Fileflop, else the date the file system
gives, or "Not known". Without the
type column, names get a small badge with the ending (MD, PNG). Text files show their first lines as their picture,
and a small dot marks files changed in the last day. The last part of the path at the top opens the folder's menu.

As columns, each folder from the top down to the one you are in has a column of its own, side by side: a click on a
folder goes into it (its things fill the next column), a click on a file selects it, a double click opens it, Left and
Right go out of and into folders. Columns are for folders: search, Recent, Starred and collections show the list
instead (Photos its tiles), and the choice is kept for the next folder.

Also: people with their own home folders (passwords, or sign-in through an OpenID Connect provider or an LDAP
directory), groups, shared sections for everyone or for chosen groups, external storage (a mounted folder: a volume mounted into the container; an NFS share; an FTP server; an S3 bucket on AWS or another S3 store; a Windows or Samba share over SMB 2 or 3. Fileflop speaks FTP, S3 and SMB itself, so nothing is mounted into the container. When an admin allows it, a member may add an FTP server, bucket or share of their own), and 15 themes besides
Fileflop's own two. Admins set up users, sign-in, shared sections, external storage and previews in the control panel, at the foot
of the sidebar; everyone's own password (changed by typing the current one too) and looks are in My settings. The look follows your system until you choose one: Sand when it is light, Ember when it is dark. At the top right are the zoom of the whole page (80 to 200 %; a click on the number goes back to 100 %), the palette button for the themes, and your name, which opens Settings and Sign out. When there is little room the zoom moves into the palette's panel and only your letter is shown. Theme and zoom follow you to every browser.

**Maintainers.** Choose Maintainer in Control panel → Users when adding or editing a user. Maintainers can
manage other accounts, groups, section permissions and server settings. They cannot promote their own
account to Admin. In the file browser they see and edit shared sections only as allowed for everyone or for
their groups. Give this role only to trusted operators. They can grant themselves section access, create
another admin or change sign-in settings.

**Access from groups.** Each setting takes one group. For OIDC use a value from the signed
`groups` claim. For LDAP use a group DN or a unique group name.

| Access | OIDC | LDAP |
| --- | --- | --- |
| Admin | `FILEFLOP_OIDC_ADMIN_GROUP=fileflop-admins` | `FILEFLOP_LDAP_ADMIN_GROUP=cn=fileflop-admins,ou=groups,dc=example,dc=com` |
| Maintainer | `FILEFLOP_OIDC_MAINTAINER_GROUP=fileflop-maintainers` | `FILEFLOP_LDAP_MAINTAINER_GROUP=cn=fileflop-maintainers,ou=groups,dc=example,dc=com` |
| Read the audit log | `FILEFLOP_OIDC_AUDITLOG_GROUP=fileflop-auditors` | `FILEFLOP_LDAP_AUDITLOG_GROUP=cn=fileflop-auditors,ou=groups,dc=example,dc=com` |

These settings do not put anyone on the sign-in allowlist. Admin takes precedence and includes audit
access. Maintainers need a separate audit grant. Direct and Fileflop group audit grants still work.
LDAP roles can also be configured under Control panel → Sign-in unless locked by the environment.

A configured role follows membership at sign-in. A missing OIDC groups claim gives no mapped access
from that login. LDAP sign-in uses the last OIDC claims for linked logins. With automatic linking and
LDAP access mappings, OIDC sign-in refreshes the matching directory entry. If an already linked
directory account cannot be verified, that OIDC sign-in is refused. Keep a working local Admin.
Before removing a role mapping, review assigned roles. Removing the setting returns that role to
manual management and leaves the last assigned role in place.

**What takes the room.** Admins and Maintainers can view and refresh the same storage metrics in
Control panel → Overview, including totals for shared sections they cannot browse. Audit log access
is independent. The Overview shows the disk of the server in three rings: by kind of file,
by person (the six biggest, then the others) and by place (everyone's own files, each shared section, the trash,
everything else on the disk, and what is free). Fileflop counts this by itself in the background, a little after it
starts and every six hours, or when an admin presses "Count again"; opening the page never starts a count. External storage is not
counted (FTP, S3, SMB and network folders, also people's files kept in one). A place with more than 2 million names,
or one that takes over ten minutes, is counted that far, and the sizes then say "more than".

**My files for members.** An admin can switch off "My files" for everyone who is not an admin (control panel,
Features, or `FILEFLOP_MY_FILES_FOR_MEMBERS=0`): members then work only in the shared sections and external storage
they were given, and start in the first of them. Their own files are not deleted or moved; while it is off, Fileflop
refuses every way into them, and their sharing links and the folders they shared stop working. Switched on again,
everything is back. Admins always keep their own files.

**External storage of members' own.** Only admins add external storage, unless an admin lets members add an FTP
server, S3 bucket or SMB share of their own too (control panel, Features, or `FILEFLOP_MEMBERS_ADD_STORAGE=1`). The
server then connects to the addresses they type, but only outside your network: never to this machine, a private,
link-local, unique-local or shared (CGNAT) address, checked on the address it really connects to. To let members reach
storage inside your network too, set `FILEFLOP_MEMBERS_STORAGE_PRIVATE=1` (only if you trust them). What admins add,
and what the environment sets, can be anywhere. Switched off, what a member added before keeps working for them (so the server still connects there) and they can
still remove it, but not add or edit any. An admin can remove it on External storage, not edit it.

**Encrypted files.** Fileflop can encrypt the files it keeps, with one key for the whole server: whoever reads the
disk or the storage directly sees names and folders, not what is in the files. Give the server a key
(`openssl rand -base64 32 > fileflop.key`, then `FILEFLOP_ENCRYPTION_KEY_FILE`) and switch it on per place:
`FILEFLOP_ENCRYPT_FILES=1` for Fileflop's own storage (everyone's My files and the sections it keeps itself),
`FILEFLOP_SECTION_<n>_ENCRYPT=1` and `FILEFLOP_MOUNT_<n>_ENCRYPT=1` for a section or a mounted folder, NFS share,
FTP server, S3 bucket or SMB share; or use the On/Off switch each place has on the control panel's Encryption page
(what the environment sets can't be changed there). Files
are encrypted as they arrive and stored with `.ffenc` after their name; in Fileflop they look and work as always.
For new resumable uploads to encrypted places, Fileflop encrypts each piece in `/data/parts` before
acknowledging it. It assembles the final encrypted file without a readable copy on disk. Allow enough
room for both copies during assembly. Older unfinished uploads may still have readable parts until cleanup.
Files that were there before stay readable until they are saved again, or until an admin presses "Encrypt what is
here now" on the control panel's Encryption page; that page also decrypts a place again and moves everything to a
new key. **Without the key the files are lost: keep a copy of it elsewhere.** It doesn't protect against whoever runs the server. A server that has a key also
encrypts what it keeps itself in `/data`: accounts and settings, notes, tags and comments about files, pads, the
small pictures and the words kept for searching. Such a server doesn't start without its key. The activity log
stays readable (names and actions, never what is in a file). What it protects, changing the key, the file format and getting files out without a server
(`fileflop --decrypt`): [docs/ENCRYPTION.md](docs/ENCRYPTION.md).

**Starred in the side list.** What you starred is listed under "Starred"; the small arrow there folds it away.

**Your own order.** Everyone puts the side list in their own order: drag a place or a fixed row (Photos … Trash)
anywhere in the list, drag a collection among the collections, and drag the headings (Shared with me, Collections,
Folders) to change which comes first. Or use "Move up" and "Move down" in the menu (right click, or a long press on a
touch screen). The order follows you to
every browser; "Put back in the usual order" is in the same menu and in My settings. The folders under "Folders" stay
as they are on disk, by name.

One image for linux/amd64 and linux/arm64: a server (Rust) that holds the files, and the page it serves, drawn with
egui in WebAssembly. Every release is on ghcr.io as `ghcr.io/edicorai/fileflop`.

## Run it

```sh
docker run -d --name fileflop -p 8080:8080 -v fileflop-data:/data ghcr.io/edicorai/fileflop
```

Then open http://localhost:8080 and make the first admin account (or set `FILEFLOP_ADMIN_PASSWORD` for the first
start: that makes an admin called `admin`). Your files and Fileflop's settings live in the `/data` volume. To reach Fileflop from other computers (for sharing links and OpenID Connect sign-in), set
`FILEFLOP_PUBLIC_URL` to the address people use, such as `https://files.example.com`.

People stay signed in across a restart or an update, until 30 days after their last visit. Signing out ends that
browser's sign-in; a new password ends the person's sign-ins in all other browsers.

**Signing in through an LDAP directory** (OpenLDAP, Active Directory): in the control panel (at the foot of the
sidebar, for admins), Sign-in, fill in the "LDAP / Active Directory" card: the address (`ldaps://ldap.example.com`, or `ldap://` with StartTLS), a service
account that may look people up, where people are (`ou=people,dc=example,dc=com`) and the filter (`(uid={name})`;
`(sAMAccountName={name})` and the id `objectGUID` for Active Directory). Optionally the groups whose members may sign
in (their DNs, separated by `;`; being in one is enough), and one whose members are admins. A CA certificate of your own goes as a file into `/data`. "Try it" checks a
name (and password) before you switch it on. People then sign in with their directory name and password on the
usual screen; a Fileflop password is tried first, so an admin with one can always get in. Someone new gets an
account only when you allow it, and joins an existing account of the same name only when you switch that on, and
never one that has a Fileflop password of its own (link those by hand under "Linked sign-in" on the Users page).

**One account for all logins of one person.** Someone who signs in through the OpenID Connect provider and also with
their directory name, or who has several logins at either, gets an account for each, unless you switch on "Link the
accounts of one person" on the directory's card (off by default; both ways in must be set up). Then every login with
the same value opens the same account, whichever comes first: the provider's claim (`preferred_username`) and the
directory's attribute (`uid`) are compared, whatever the capitals. For people with several logins, use what those
share: the claim `email` and the attribute `mail`. Only switch it on when the two name one person and people can't
change them themselves; an address the provider says it didn't verify is never used. The account has the groups of all
its logins, and is an admin when one of them is in the admin group, each as it was at that login's last sign-in.
Accounts with a Fileflop password are never linked, and someone whose account is disabled stays out with their other
logins too. Accounts a person already has become one once each login was used again: the oldest is kept, with the
groups of all, and the others' files in a folder "From <its name>"; sharing links and API keys of the others end.

**Names from the directory.** With a directory set up, Fileflop also asks it about people who sign in through the
provider: their full name, e-mail address and company (`company` or `o`) come from there, and follow it when they
change. The person is found by username (the claim and attribute under "Who may sign in"), else by e-mail address. What
an admin typed stays. It gives no rights, and a directory that is away never keeps anyone out.

**Only certain groups may sign in through the provider.** On the provider's card, "Only these groups may sign in"
takes names with commas. Then only someone whose `groups` claim holds one of them (whatever the capitals) gets in;
everyone else is told "Your account isn't in a group that may use this Fileflop.", also when they already have an
account, and no account is made for them. Fileflop asks the provider for the scope `groups` whenever groups are
wanted (names there, or a group filled at sign-in); switch that off on the same card if the provider refuses the
scope. Signing in with a Fileflop password (accounts made by an admin, and the first admin) is affected by neither
this nor the directory's groups. A refused sign-in is noted in the activity log, without the person's groups.

**Users** (control panel, Users) is a table with a quick search; a click on a column sorts by it, a click on a
person opens their page: where their files are, full name, e-mail, company, a note and an expiry date, besides the
password, the role and the linked sign-in. After the expiry date (by the server's clock) the person can't sign in and pages they have open stop
working. The time of their last sign-in is kept, whichever way they came in. The OpenID Connect provider and the directory
fill in a name and an e-mail address, never over what an admin typed. E-mail
addresses are shown only to admins and never written to the server's output.

**Lists and their pages.** Groups, shared sections, external storage, API keys and sharing links are tables too. A
click on a group, section or storage opens its own page: who sees it (with Save), where it is, and at the foot
Remove (asked first). A pencil beside the name renames it. One set in the environment (`FILEFLOP_SECTION_<n>_…`,
`FILEFLOP_MOUNT_<n>_…`) opens read-only and names its variables. A key or link is revoked from its row, with a second
press to be sure. "New user", "New group", "New shared section" and "New external storage" open a form of their own;
once added, a new user's or group's page opens. External storage made in the control panel has **Edit** on its page:
the same form, filled in (the kind stays; passwords and secret keys are never shown, and an empty field keeps the one
saved). An admin edits storage for everyone or for groups, and their own; storage someone added for themselves only
they edit (a member while members may add storage). Encryption is switched on the Encryption page, not here. **Try it**, in the
new and the edit form, connects with what is typed and counts what is in the top folder, changing nothing.

**Who may sign in, and the login screen** (Sign-in page). "Login screen" chooses what people see first when a provider
(SSO) is set up: both ways side by side, SSO in the middle, or the name and password in the middle; the other way is
then a small button in the top right corner. It only changes the screen: both ways keep working. "Who may sign in"
holds the groups of the provider and of the directory, and people named one by one, who need no group. With no group
and no person named, everyone the provider or the directory knows may sign in, and the page says so. `alice` is alice
at any domain, `alice@example.com` only that one. The names are compared with the provider's claim
`preferred_username` and with the attribute in the directory's sign-in filter; `FILEFLOP_OIDC_USERNAME_CLAIM` and
`FILEFLOP_LDAP_USERNAME_CLAIM` name others. Choose a claim people can't change themselves. It is checked at every
sign-in; Fileflop passwords aren't affected. Groups given by the environment are locked on the page; take the variable
out and restart, and they stay as they were and can be changed there. Each list is a row per group or person: type one
and press Enter, or paste a whole list with one on each line (LDAP DNs keep their commas); remove them one by one or
all at once. A long list scrolls and gets a filter. The page shows the ways in (OIDC, LDAP) at the left and the login
screen and who may sign in at the right; in a small window, one under the other.

**Others may ask for access** (the same card, `FILEFLOP_SIGN_IN_APPROVAL=true`; off by default). Beside the groups and
the people named, everyone else the provider or the directory vouches for may knock: at their first sign-in they get
an account that waits, without a folder, and are told an admin has to approve them. With no group and no person named,
every new person waits. The Users page lists them above the table, with Approve (they come in from now on, in a
group or not, until switched off) and Refuse (the account goes, and they can't ask again until "Let them ask again" on
the Sign-in page). Someone waiting who is named or put in a group later comes straight in. The variable is kept in the
accounts file like the groups: taking it out leaves the switch as it was.

**Sync users now** (Users page, with a directory set up): makes the account of everyone the directory's groups and the named people let
in, before their first sign-in, so their folders, groups and sections can be prepared. Who is let in, and each new
account (name, full name, e-mail, admin, groups, the directory's way in), is decided by the same code as a first
sign-in, so a later sign-in through the directory, or through the OpenID Connect provider while "One account for the
directory and your organisation's sign-in" is on, lands on that account. Accounts there already are left alone.
Nobody is removed or switched off: people no longer in the groups are listed, to be disabled or deleted one by one.
Long directories are read in pages (up to 20,000 people). The sign-in filter must compare the name with one
attribute, like `(uid={name})`. With `FILEFLOP_LDAP_SYNC_HOURS=6` the same sync runs a minute after the start and
then every 6 hours. Only a directory can list people: sign-in through OpenID Connect alone can't.

**Where people's files are.** "My files" is kept in Fileflop's own storage (in `/data`), unless it is in a folder of a
mounted source (a volume or NFS share mounted into the container; not FTP, S3 or SMB, which aren't folders on the
server). On a user's page, "Choose a folder…" browses the mounted sources (with "New folder") and "Back to the
default" undoes it. On the Users page, "Where new users' files go" sets a default for new accounts (made by a sync, a
first sign-in or New user): a mounted source and a path like `users/{name}`, where `{name}` is the sign-in name before
the "@" (`alice@example.com` gives `alice`) and `{login}` all of it; or `FILEFLOP_HOME_TEMPLATE=<mounted source's
name>/users/{name}`. The folder above `{name}` must be there; each user's own folder is made, or taken when it is
there already, also when it differs only in capitals (`Alice` for `alice`). People made before keep their place,
unless an admin gives them the default from the list there. Nothing is ever moved or deleted when a place changes:
the old files stay where they were and are back when switched back. Two people never get one folder, nor one inside
another's, nor one around a shared section; a name that can't be a folder is refused (that account keeps Fileflop's
own storage, and the sync's report says so). Fileflop keeps its hidden `.fileflop` folder (notes, stars, trash) in the
chosen folder; folders the person shared with others stop being shared, their sharing links stay with the old place.
When the mounted source isn't there (an empty mount point, an NFS share that is down), the person is told their files
can't be reached, and nothing is written anywhere in their place. The image runs as user 10001: it must be able to
write there. Give the mounted source to admins only, or every member who sees it sees everyone's folders.

**Groups and what people may do** (control panel, Groups): a group has a name and people, ticked by hand, or filled
at every sign-in when the directory or the OpenID Connect provider (its `groups` claim) names a group of the same
name. A shared section, and external storage an admin adds, is for everyone or only for chosen groups, each to view or to
edit (Shared sections and External storage, "Access…"); a folder can be shared with a group. On a person's form and a group's form, permissions can be switched off:
uploading (and new folders, saving pads as files, and copying, duplicating, zipping, unzipping or sending files to another
place), downloading (looking stays), making sharing links (which needs downloading too; a link works only while the
person who made it may still make links, download and reach that place, and works again when they may), sharing with people, the Scratchpad, and emptying the trash (which also covers deleting for good at once); and a storage quota for
the person's own files, the trash included. The strictest setting wins: a permission is off when it is off for the person or for any group they are
in; the smallest quota counts. Admins always have every permission and no quota. The server checks every request; the page only hides
what is off.

**Storage quotas.** Users, "Storage quota for everyone's files": one quota for the own files of everyone who has none of
their own or of a group (off unless switched on; `FILEFLOP_HOME_QUOTA_MB`). Each shared section can have its own, on its
page (`FILEFLOP_SECTION_<n>_QUOTA_MB`). The trash counts. Uploads, pasted pictures, copies, sending to another place,
zipping, unzipping (what comes out), saving in an editor or the text editor, and a pad saved as a file are refused when they
don't fit, with what is left. A place with very many files (a section on a network folder) is counted in the background;
until then nothing is refused for its quota. At the foot of the side list a small ring shows how full the place shown is:
"12.4 GB of 50.0 GB used" with a quota, else the disk it is on ("420 GB free of 2.0 TB"), red from 90 %; and a lock says
whether new files there are stored encrypted. Deleting a group takes it out of shared sections and external storage and ends what was shared with it; a section or
mount that was only for groups then stays closed to everyone but admins.

**Server performance.** The 16 request workers have room for 64 waiting requests. When that queue fills,
the server returns HTTP 503 with a five-second retry delay. A normal `/healthz` check bypasses the queue.
The control panel overview shows worker and queue use and average request queue, folder listing and
index scan times. It refreshes every five seconds while open. Signed-in admins can open `/api/performance` for current queue depth, active workers, rejected requests,
incomplete scans and index write failures. Queue wait, worker handling, folder listings, index scans and
index saves each report a count, total time and longest time in microseconds since startup. Worker timings
exclude dedicated transfer threads. The counters contain no filenames or account details and reset on restart.

**Large folders.** For folders with more than 1,000 visible entries the browser can show the first 250
and then fetch up to two batches at once, each with at most 8,000 entries. A folder with 10,000 files
takes three requests, including the preview. The server prioritizes names in natural order
(“file 2” before “file 10”). Folder grouping and custom sorts can move entries as more arrive. The browser puts the batches back in order as they arrive.
Refreshing keeps the previous list visible until the new one is complete. The server caches only names for up to
30 seconds, checks the directory for changes on each request and reads file details again. The cache
holds at most 32 snapshots and 200,000 names. Expired or changed snapshots return a fresh full listing.
Concurrent requests for the same batch share the file details being read. Later requests read them again.
The sidebar waits for the current folder before starting a recursive scan. Folder listings and background
search scans share a limit of twelve extra threads, with up to three helpers per batch. Background
indexing also avoids starting parallel reads for 250 ms after a listing offers another batch.

On `/api/performance`, `uploads` and `downloads` report active requests, bytes, failures and durations
in microseconds. Upload pieces count individually. Download bytes measure server reads, so they cannot
confirm a browser saved a file. Compare successive byte counts over time to measure throughput.
`upload_resumes`, `upload_verification_errors` and `download_ranges` count resumed starts, failed
verification and partial responses, including media seeks.

To test recovery locally, run `cargo build -p fileflop-server --bin fileflop` followed by
`python3 scripts/check-transfers.py` from the repository root. The script starts a disposable loopback
server, interrupts a 36 MiB upload, restarts twice and checks the resumed file and ZIP against the
original SHA-256. It deliberately cuts both downloads, so two incomplete transfers are expected.
The rates include local disk and server work and do not predict network speeds.

`listing_names` measures directory reads and sorting on cache misses.
`listing_metadata` measures file detail reads for a batch. To spot stalls on network storage,
`listing_stat_over_50ms` tracks individual metadata calls taking at least 50 ms.
`joined_listings` counts requests that shared an in-progress batch. For background search, `index_walk` measures discovery and `index_content` measures
reading changed files and updating the in-memory index. These are parts of the total `index_scan` time.

**The control panel** opens with how everything stands: what needs an admin (mail that failed, storage that can't be
reached, a disk almost full), a line for each area, and the free space on the disk of `/data`. "Find a setting" goes
to a setting by a word of it, or by its environment variable. What you typed and didn't save stays until you save or
discard it, also when you open another page of the panel.

**Features** (control panel, Features) switches the Scratchpad, comments, folder upload and the update check on
or off for everyone, admins too, and whether agents work inside documents; sharing links and editing in the browser too, which are also switched on their own pages
(Sharing links, Previews and editors). Off is refused by the server and hidden in the page; nothing is deleted: links
stop answering, comments and pads are kept, and all of it is back when switched on again. ("Add a folder…" in the
New menu uploads a folder with what is inside it.)

**Branding** (control panel): this Fileflop's name (1 to 40 characters) and a logo of its own (PNG or
JPEG, at most 512 KB; kept as a small PNG), shown on the sign-in page and at the top of the sidebar, and the theme
of people who haven't chosen one ("Match system" in their My settings then means this theme). Also the icon of the
browser's tab (on the sign-in page too): a white F on an orange tile unless chosen otherwise, an orange F on a dark
or a white tile or on its own, the earlier icon, or the uploaded logo.

**Languages** (control panel): the pages come in English, Dutch, German, French and Spanish. An admin chooses
which of them people can pick and the one they start with (also the sign-in screen's). Everyone picks their own in
My settings or in the menu under their name; on the sign-in screen, the small chooser at the top left. What the
server says (messages and errors), e-mails, the page of a sharing link and the editors are still in English.

**Sharing links** (control panel) lists everyone's links: who made it (not known for old links in sections and
mounts), what it shares, when, when it expires and its downloads, with "Revoke". Only a link's first characters are
shown. Links have no passwords. "New links work for" sets the days a new link works (30 at first; "Never end" too);
links made before keep their own last day.

**Downloads.** Use the browser’s downloads panel to see progress and resume interrupted transfers.
For folders and password-protected ZIPs, the signed-in page requests a temporary archive. Fileflop stores
up to four encrypted snapshots under `/data/work`, each limited to 2 GiB and a share of free space.
A snapshot can be resumed in the same session for up to 15 minutes. Its key lives only in memory.
After a restart, expiry or eviction, start the download again. Fileflop checks access again on resume.
If preparation takes more than 20 seconds of writing or runs out of budget, Fileflop falls back to
streaming. An interrupted stream needs a fresh download.

**Encrypted downloads**: "Download encrypted…" in the menu of a file or folder gives a zip file whose files are
locked with a password (AES-256). Windows Explorer and the macOS Finder can't open such a zip: use a program such
as 7-Zip. Each person chooses in My settings, "When I download": never encrypt, ask every time, always encrypt
zip downloads (folders and several files at once), or always encrypt every download (a single file then comes in a
zip of its own). The names of the files and folders inside stay readable; only what is in the files is locked. A default password is optional; without one, Fileflop makes a password for each encrypted download
and shows it once. The default password is kept readable by Fileflop only, in
`/data/config/prefs/<person's id>.secret.json` (file mode 0600), never shown again, logged or put in an address.
Only downloads from the page are encrypted; sharing links and API keys download as before. Clients that do not request a snapshot receive a streamed ZIP.

**E-mail** (control panel, E-mail): the mail server's name and port, its security (TLS, usually
port 465, or STARTTLS, usually 587; no TLS only to a mail server on the same computer), the name and password
Fileflop signs in with there, and the address and name mails come from. Links in mails start with
`FILEFLOP_PUBLIC_URL` unless you type another address. "Send a test mail" sends one to your own address (set it on
the Users page) and says what happened: sent, nothing answers, wrong password, or no answer in time (it waits up to a minute).
The password is kept like the directory's: in `/data/config/accounts.json`, never shown again or written anywhere
else. Fileflop then mails people when a folder is shared with them (also through a group), when someone else
comments on something in their own files (comments in shared sections mail nobody), and a week before their
account's last day (once for each last day). Only people with an e-mail address get mails; each person can switch
each kind off in My settings, "Mail me when". Mails are short plain text with a link to the folder, never a password or
a token, and there are no password-reset mails. They are sent in the background, with a few tries; the E-mail page
lists the last 200 (who, which kind, sent or why not), never the address or the text.

### Settings from the environment

Sign-in, e-mail, shared sections and mounts can also be given as environment variables, for Docker and Kubernetes.
They win at every start: the control panel shows them with a lock ("Locked settings come from environment variables") and the server
refuses a change to them; what they don't set stays changeable there. Each value passes the same checks as in the
control panel. A wrong one is said in the server's output by the variable's name (never its value), and that part
stays as it was. Giving any variable of a part switches it on, unless its `…_ENABLED` is `0`. Switches are `1` or
`0`; an empty variable counts as not set.

Every secret can come from a file instead: the variable's name with `_FILE`, holding the file's path (the line end
at its end is dropped). A file that is missing or can't be read stops the start, with the variable's name. Secrets
from the environment stay in memory: never written to `/data`, never in the output, never shown in the page.

| Variables | What they set |
|---|---|
| `FILEFLOP_OIDC_ENABLED`, `_ISSUER`, `_CLIENT_ID`, `_CLIENT_SECRET`, `_CREATE_ACCOUNTS`, `_GROUPS`, `_GROUPS_SCOPE`, `_CA_CERT` | Sign-in through your organisation (OpenID Connect). `_GROUPS`: names with commas; then only people whose `groups` claim holds one of them, or who are named on the Sign-in page, may sign in there. The groups stay when the variable goes, and can then be changed on that page (`_MEMBER_GROUP` of LDAP too). `_GROUPS_SCOPE=0`: don't ask the provider for the scope `groups`. `_CA_CERT`: for a provider whose certificate a private CA made, that CA's certificate (PEM), a file in `/data`; then only that CA is trusted there |
| `FILEFLOP_LDAP_ENABLED`, `_ADDRESS`, `_STARTTLS`, `_BIND_DN`, `_BIND_PASSWORD`, `_BASE`, `_FILTER`, `_ID_ATTRIBUTE`, `_NAME_ATTRIBUTE`, `_MEMBER_GROUP`, `_ADMIN_GROUP`, `_MAINTAINER_GROUP`, `_JOIN_BY_NAME`, `_CREATE_ACCOUNTS`, `_JOIN_PROVIDER`, `_JOIN_CLAIM`, `_JOIN_ATTRIBUTE`, `_CA_CERT` | Sign-in through a directory (LDAP); `_MEMBER_GROUP` takes several DNs separated by `;`; `_CA_CERT` is the CA certificate's file in `/data`; `_JOIN_PROVIDER=1` makes one account of all logins of a person, at the provider and in the directory, matching the provider's claim `_JOIN_CLAIM` (`preferred_username`) with the directory's attribute `_JOIN_ATTRIBUTE` (`uid`) |
| `FILEFLOP_OIDC_USERNAME_CLAIM`, `FILEFLOP_LDAP_USERNAME_CLAIM` | What the people named under "Who may sign in" are compared with: a claim of the provider (`preferred_username`) and an attribute of the directory (the one in `_FILTER`). Only set here; they switch nothing on |
| `FILEFLOP_MAIL_ENABLED`, `_HOST`, `_PORT`, `_SECURITY` (`tls`, `starttls`, `none`), `_USER`, `_PASSWORD`, `_FROM_ADDRESS`, `_FROM_NAME`, `_PUBLIC_URL` | E-mail; `_PUBLIC_URL` is what links in mails start with |
| `FILEFLOP_EMBEDDINGS_URL`, `_MODEL`, `_KEY`, `_QUERY_PREFIX`, `_TEXT_PREFIX`, `_ENCRYPTED` (1: also what is kept encrypted), `_CA_CERT` (a private CA's certificate, a file in `/data`, trusted besides the public CAs; not set: the CA files of sign-in), `_ENABLED` | Search by meaning: the embedding server |
| `FILEFLOP_MY_FILES_FOR_MEMBERS` | `0`: people who are not admins have no "My files" (their files stay where they are); `1` or not set: they do |
| `FILEFLOP_HOME_TEMPLATE` | Where new users' "My files" are made: `<mounted source's name>/users/{name}` (`{name}`: the sign-in name before the "@"; `{login}`: all of it); not set: Fileflop's own storage |
| `FILEFLOP_LDAP_SYNC_HOURS` | Every how many hours the accounts of the directory's groups are made, as "Sync users now" does (and once a minute after the start); not set or `0`: only by the button |
| `FILEFLOP_MEMBERS_ADD_STORAGE` | `1`: people who are not admins may add an FTP server, S3 bucket or SMB share of their own; `0` or not set: only admins add external storage |
| `FILEFLOP_HOME_QUOTA_MB` | The storage quota of the own files of everyone who has none of their own or of a group, in MB (1 MB = 1,000,000 bytes; `50000` is 50 GB); `0` or not set: none. Admins have none |
| `FILEFLOP_LINK_DAYS` | How many days a new sharing link works: `30` unless set, `0`: new links don't end, at most `3650`. Links made before keep their own last day |
| `FILEFLOP_MEMBERS_STORAGE_PRIVATE` | `1`: what members add may also be inside your network (this machine, private and link-local addresses); not set: only outside it |
| `FILEFLOP_FOLDERS` | Where the folder chooser of the control panel starts and stays: `/mnt` unless set. Give volumes to the container under it |
| `FILEFLOP_SECTION_<n>_NAME`, `_FOLDER`, `_WRITABLE`, `_EVERYONE`, `_GROUPS`, `_QUOTA_MB` | A shared section, numbered from 1. Without `_FOLDER` its files are kept in the data volume (`sections/<name>`). `_GROUPS`: names of groups made in the control panel, with commas; then it is only for them (unless `_EVERYONE=1`), to change when `_WRITABLE=1`. `_QUOTA_MB`: the most it may hold, its trash too, in MB |
| `FILEFLOP_MOUNT_<n>_NAME`, `_KIND` (`folder`, `nfs`, `ftp`, `s3`, `smb`), `_FOLDER`, `_NFS_SOURCE`, `_FTP_HOST`, `_FTP_PORT`, `_FTP_USER`, `_FTP_PASSWORD`, `_FTP_DIR`, `_WRITABLE`, `_EVERYONE`, `_GROUPS` | A mount, numbered from 1: for everyone, or with `_GROUPS` (names of groups made in the control panel, with commas) only for them (unless `_EVERYONE=1`), to change when `_WRITABLE=1` |
| `FILEFLOP_MOUNT_<n>_S3_ENDPOINT`, `_S3_REGION`, `_S3_BUCKET`, `_S3_PREFIX`, `_S3_ACCESS_KEY`, `_S3_SECRET_KEY`, `_S3_PATH_STYLE` | An S3 bucket (`_KIND=s3`): the store's address (`https://s3.example.org`; not set: AWS), the region (not set: `us-east-1`), the bucket, a folder in it, the keys; `_S3_PATH_STYLE=0` puts the bucket in the host name (on by default for a store that isn't AWS) |
| `FILEFLOP_MOUNT_<n>_SMB_SERVER`, `_SMB_PORT`, `_SMB_SHARE`, `_SMB_DIR`, `_SMB_DOMAIN`, `_SMB_USER`, `_SMB_PASSWORD` | A Windows or Samba share (`_KIND=smb`): the server, the port (not set: 445), the share, a folder in it, the domain or workgroup, who signs in |
| `FILEFLOP_ENCRYPT_FILES` | `1` encrypts new files in Fileflop's own storage (My files, sections without a folder of their own); `read`: nothing new is encrypted, what was encrypted is still opened. Once it was on, encrypted files stay opened when the variable is taken away. Needs `FILEFLOP_ENCRYPTION_KEY_FILE`: without it nothing can be written there |
| `FILEFLOP_SECTION_<n>_ENCRYPT` | The same for one shared section with a folder of its own |
| `FILEFLOP_MOUNT_<n>_ENCRYPT` | For every kind of mount: `1` encrypts what Fileflop puts there (the server needs `FILEFLOP_ENCRYPTION_KEY_FILE`; without it nothing can be sent there); `read`: nothing new is encrypted, what was encrypted is still opened; `0` or not set: not encrypted |
| `FILEFLOP_ENCRYPTION_KEY_FILE` | A file holding the key files are encrypted with: 32 random bytes as base64 (`openssl rand -base64 32`). Never kept in `/data`. A file that can't be read or holds no key stops the start |
| `FILEFLOP_ENCRYPTION_OLD_KEY_FILES` | Files with earlier keys (with commas), to still open what was encrypted with them after the key changed |
| `FILEFLOP_THEME_LIGHT`, `FILEFLOP_THEME_DARK` | The themes people start with, on a light and on a dark system (`light`, `harbour`, `porcelain`, `stone`, `moss`, `ink`, `sand`, `dune`, `sage`, `dark`, `graphite`, `indigo`, `evergreen`, `abyss`, `ember`, `fileflop-day`, `fileflop-night`). Without them: Sand and Ember. Everyone can still choose their own in My settings |
| `FILEFLOP_LANGUAGES` | The languages people can choose, with commas: `en`, `nl`, `de`, `fr`, `es` (not set: all five). Locked on the Languages page while set |
| `FILEFLOP_LANGUAGE` | The language people start with, and the sign-in screen's: one of those above (not set: `en`). Everyone can still choose their own |
| `FILEFLOP_ADDRESSES` | `1` (also when not set): every folder, file and screen has an address in the browser (back and forward, reload, "Copy address"); `0`: off. Locked on the Features page while set |
| `FILEFLOP_TAB_ICON` | The browser tab's icon: `orange` (a white F on an orange tile; also when not set), `dark`, `white` (an orange F on a dark or a white tile), `plain` (an orange F alone), `folder` (the earlier icon) or `logo` (the uploaded logo; while there is none, `orange`). Locked on the Branding page while set |
| `FILEFLOP_SIGN_IN_BACKGROUND` | What is behind the sign-in screen: `solid` (the theme's plain colour, also when not set) or `scenic` (a painted sky over hills, in the colours of the theme; it then also lies behind the files: clear at the foot of the window, fading when a list reaches down there). |
| `FILEFLOP_ADMIN_PASSWORD` | The first admin's password, read only while no account exists |

Secrets (also as `…_FILE`): `FILEFLOP_OIDC_CLIENT_SECRET`, `FILEFLOP_LDAP_BIND_PASSWORD`, `FILEFLOP_MAIL_PASSWORD`,
`FILEFLOP_EMBEDDINGS_KEY`,
`FILEFLOP_MOUNT_<n>_FTP_PASSWORD`, `FILEFLOP_MOUNT_<n>_S3_SECRET_KEY`, `FILEFLOP_MOUNT_<n>_SMB_PASSWORD`, `FILEFLOP_ADMIN_PASSWORD`. While a password comes from the environment, the
server and name it is sent to can't be changed in the control panel either.

A section's or mount's id is made from its name, so it is the same at every start (a new name is a new section).
A section of the control panel with the same name is set aside while the variable is there, and its id is taken
over; it comes back as it was when the variable goes. A section or mount no longer in the environment is no longer
in Fileflop at the next start (the output says so); its folder and files are untouched.

To move what was set in the control panel into variables: control panel, This server, Export settings.
`fileflop-settings.env` holds a `FILEFLOP_…=value` line for every setting that has a variable, ready for a
config.properties or env file; each password or key that is set is only a comment naming its `_FILE` variable.
`fileflop-settings.json` holds everything set there, also what has no variable (features, fields, view defaults,
groups, each account's sign-in name, full name, role and rights, and the people named under "Who may sign in"). Neither holds a password or key, files,
people's own choices, links, shares or pads. Each download is noted in the activity log; nothing is read back.

```sh
docker run -d --name fileflop -p 8080:8080 -v fileflop-data:/data -v /srv/team:/mnt/team \
  -e FILEFLOP_PUBLIC_URL=https://files.example.com \
  -e FILEFLOP_MAIL_HOST=mail.example.com -e FILEFLOP_MAIL_FROM_ADDRESS=fileflop@example.com \
  -e FILEFLOP_MAIL_USER=fileflop -e FILEFLOP_MAIL_PASSWORD_FILE=/run/secrets/mail-password \
  -v "$PWD/mail-password.txt:/run/secrets/mail-password:ro" \
  -e FILEFLOP_SECTION_1_NAME=Team -e FILEFLOP_SECTION_1_FOLDER=/mnt/team -e FILEFLOP_SECTION_1_WRITABLE=1 \
  ghcr.io/edicorai/fileflop
```

On Kubernetes, plain settings come from a ConfigMap and secrets from a Secret mounted as files
(`deploy/kubernetes/settings.yaml` and `deployment.yaml` do this):

```yaml
      containers:
        - name: fileflop
          envFrom:
            - configMapRef: { name: fileflop-settings }   # FILEFLOP_OIDC_ISSUER: https://login.example.com/realms/office, …
          env:
            - name: FILEFLOP_OIDC_CLIENT_SECRET_FILE
              value: /run/secrets/fileflop/oidc-secret
          volumeMounts:
            - { name: secrets, mountPath: /run/secrets/fileflop, readOnly: true }
      volumes:
        - name: secrets
          secret: { secretName: fileflop-secrets, defaultMode: 0440 }   # key oidc-secret
```

A Compose file with configuration and a Kubernetes example that builds on these manifests from a folder of your
own are on [the site](https://edicorai.github.io/fileflop/#run). Examples to start from, in [deploy/](deploy/):

- **One machine:** `docker compose -f deploy/docker-compose.yaml up -d`
- **Kubernetes:** set your host in `deploy/kubernetes/ingress.yaml` and `deployment.yaml`, then
  `kubectl apply -k deploy/kubernetes`. One pod with a volume for `/data`, HTTPS through an ingress (written for
  ingress-nginx and cert-manager), the `restricted` Pod Security level, and a network policy that lets only the
  ingress controller in.

Things are moved by dragging: files and folders onto a folder in the list, in the path at the top or in the side
list (hold one over a folder for a moment and it opens), onto the trash, or onto another place (which copies).
Holding Alt copies instead of moving; a move can be taken back for a few seconds. A name that is already taken is
never overwritten: both are kept. Files dragged in from your computer land in the folder they are dropped on.
An upload that takes more than a moment shows a card at the bottom right with how far it is, the speed and the
time left, and Cancel (a file cut off is not kept); leaving the page while one runs asks first. Files bigger than
32 MB use resumable uploads. The browser first reads the file in small slices to calculate SHA-256,
which the server checks before publishing. Pieces vary from 1 to 16 MB, with fewer simultaneous files on
slow connections. When the connection drops, the card says "Waiting for
the connection…" and the upload goes on by itself once it is back; after a reload, choose or drop the same file into
the same folder again and it goes on from where it was. A completion receipt kept for one hour lets a
retry recover after a server restart. Across volumes the server copies to a hidden staging file and
publishes it only when complete. The destination must support exclusive rename or hard links.
What has arrived of an unfinished file waits in
`/data/parts`, outside everyone's files, counts towards the quota of the place it goes to, and is removed after
three days untouched (Cancel removes it at once; at most 20 unfinished files per person). When you upload several files to the same place at once, each
piece reserves room while it arrives. After an interruption only the bytes received count. A folder dropped
on the page starts going while it is still being read (the card counts the files found), files keep going while
the tab is in the background, and the folder shown fills in every few seconds as they arrive.

Deleting moves things to the trash. The delete question also offers "Delete for good…" (and Shift+Delete in the
list goes straight to it): it asks once more, then deletes at once, without the trash. That needs the permission
to empty the trash, and isn't offered in a folder someone else shared with you (what you remove there waits in
their trash). It is written in the audit log as deleted for good.

**Compare**: select two text files, right click, "Compare the two". They show side by side with the lines that
differ marked (red: only at the left, green: only at the right, and within a changed line the part that changed);
the arrows, or Alt+Down and Alt+Up, go from one difference to the next. Nothing is changed in either file.

A text file that is looked at has "Wide" (the whole width of the window) and "Wrap" (long lines over several
rows) in its top line, beside "Copy" and "Edit"; the choice is kept.

**New** in the sidebar also makes an empty text or Markdown file in the folder shown. A right click on a selection
has "New folder with these…": a new folder here, with the selection moved into it.

The **Scratchpad** (the big button in the sidebar) holds pads of plain text. It can also sit beside your files: pull
its left edge to the right, or press "Beside your files"; the pad then stays while you browse, with one small mark per
pad at the right. A right click on a pad gives it a colour. A pad has two ways out: "Download"
hands the text to your browser as a file, without keeping it in Fileflop; "Save a copy in your files" makes a file of
it in the folder you were in. What you type is kept by itself and
shows at once in every browser you have a pad open in; two browsers can type at the same time. A pad keeps its
history (a version a few minutes after you stop typing; all of the last day, then one an hour for a month, then one
a day) and any version can be looked at, brought back or copied to a new pad. A pad's text can be saved as a file in
a folder, and a text file can be opened as a new pad. The editor has line numbers and find (Ctrl+F); an older version shows which
of its lines are no longer in the pad. The eye button in a pad's top line chooses whether long lines wrap, how
big the text is, and whether the text is shown as Markdown beside it (in a narrow window, instead of it). A line
starting with `- [ ]` or `- [x]` gets a box, in the text and in the preview: a click ticks or unticks it, as an edit
like any other. Under the text, a quiet line counts its words and characters (of the selection, when there is one).
Keys: Alt+Enter makes a new pad, Alt+Up and Alt+Down open the pad above or below in the list (Option on a Mac). A pad can be pinned to the top of the list (the pin on its card, kept with the pad), and with more
than eight pads a field above the list filters them by title and first lines. A removed pad stays under "Removed pads" for 30 days and can be brought back.
A pad can be shared with people and groups
(the people icon in its top line; it takes the "Share folders with people" right), each "Can read" or "Can edit": it
shows in their list "from" you, and everyone who has it open sees the others type. Only its owner renames, removes or
shares it, or sees its history; someone it is shared with can "Leave" it. A picture pasted into a pad, or a file
dropped on it, is kept in the folder "Scratchpad" of "My files" (as an upload: it needs the upload right and room),
and its place goes into the pad as a line of text; in a shared pad the others see that line, not the file. Pads live in `/data/pads` (not among the
files) and hold up to 1 MB of text. Fileflop runs as one server: pads are not shared between copies of it.

Every open page shows changes by itself: an upload, a rename or anything else done in another browser, by another
person in a shared section, or by another program in a folder that is open (looked at every few seconds). For
this each page keeps one connection to the server open (`/api/events`). A proxy in front of Fileflop must pass
that answer on as it comes (no buffering) and not cut it within half a minute; if it can't, the page looks again
by itself every half minute. Fileflop runs as one server: two copies behind one address wouldn't tell each other.
Uploads are big requests: a proxy must let `/api/upload`, `/api/upload/piece` (pieces up to 16 MB), `/api/remote/upload`
and `/api/edit/save` through without a small body limit, as `deploy/kubernetes/ingress.yaml` does.

**Audit log access.** Only Admins have access by default. In Control panel → Users or Groups, an Admin can
turn on “Allow viewing the audit log” for a person or group. A direct grant or any group grant is enough.
Members with access get an Audit log entry in the sidebar without other control panel permissions.
Maintainers also need a grant. Only Admins can assign this permission or change the membership,
name or sync settings of groups with this permission. Directory sync still applies.

**The audit log** (control panel, Audit log) lists who signed in and from which address, refused sign-ins,
uploads, downloads (from Fileflop and through sharing links), renames, moves, copies, the trash, new folders and
files, sharing links made and revoked, folders shared with people and ended, and changes to people and settings, newest first, by person, kind and day; "Find in the log" looks through all the days kept for words of an event (its sentence, file, person or address).
People are shown by their full names when they have one, with the sign-in name beside it, and "Find in the log" finds either. Everyone sees their own last sign-ins in My settings. It is kept in `/data/log`, one file a day (days in UTC), for 90
days (`FILEFLOP_LOG_DAYS` changes that). Passwords, sign-in and link tokens, secrets and what is in files or pads
are never written there; a name typed at a refused sign-in only when it is someone's. Five wrong passwords from
one address in a minute make that address wait a minute. Behind a proxy, set `FILEFLOP_TRUST_PROXY=1` so the
address the proxy saw (the last one in `X-Forwarded-For`) is used; without it every sign-in seems to come from the
proxy, and one person's wrong tries make everyone wait. Set it only when nobody can reach Fileflop but through the proxy.

**A newer version.** Once a day Fileflop asks the registry its image comes from (ghcr.io) which versions there
are, and admins see in My settings whether a newer one is out, with a link to what is new. Only that question leaves
the server; nothing about your Fileflop is sent. Switch it off on the Features page of the control panel ("Update
check"); on a server without a way out the newest version is simply "not known".

**Agents (MCP).** An agent such as Claude Code or Codex can read and write your pads and text files: Fileflop speaks the
Model Context Protocol at `/mcp`. "Connect an agent" in My settings asks what it may see: the Scratchpad,
each place and any folder you add has its own access (no access, read, or read and write). Then it gives you a command
to run in your own terminal, for Claude Code or Codex, or a setup to paste in another agent. For Claude Code:

    claude mcp add --transport http --scope user fileflop https://files.example.com/mcp --header "Authorization: Bearer ffk_…"

For Codex (macOS and Linux), which keeps it in its own settings:

    codex mcp remove fileflop >/dev/null 2>&1; printf '\n[mcp_servers.fileflop]\nurl = "https://files.example.com/mcp"\nhttp_headers = { Authorization = "Bearer ffk_…" }\n' >> "${CODEX_HOME:-$HOME/.codex}/config.toml" && codex mcp list

The command holds your key: don't paste it into a chat with an agent, or the key stays in the chat history. The setup for
another agent has the key in it too, so it does stay in that chat. An agent's key works at `/mcp` only. It can add a
file of any kind, such as a PDF, where it may write (`upload_file`), and fetch any file it may read (`download_file`); a
bigger file goes with a one-time ticket straight to or from the server. It can also make folders, move, rename and copy,
read the text of PDFs and office files, and add tags, comments and field values. It can't delete or share. What an agent reads goes to the company whose model
it uses, also from encrypted places.

It can also work inside Word, Excel, PowerPoint and PDF files: read and change paragraphs, cells and formulas, slides and
pages, and look at a picture of a page. The image has the command-line programs of the four editors for this, in
`/usr/share/fileflop/crafts` (`FILEFLOP_CRAFTS` names the folder; without it these tools aren't there). Fileflop gives such a
program a copy of the one file in a scratch folder in `/tmp` and puts the result back itself: the agent never names a
file to it, the version of before goes to the trash, and a file someone has open in an editor isn't changed. An admin
switches it off on the control panel's Features page. The programs make the image about 340 MB bigger (about 170 MB more to
download; measured for amd64). The tools and the fine print: [docs/API.md](docs/API.md#agents-mcp).

**API keys.** A script can use Fileflop as you with a key, made in My settings ("API keys": a name, read only or read and write, an optional expiry date). The key is shown once and kept only
scrambled; it is sent as `Authorization: Bearer ffk_…`. It can do what you may, never more, and only with files,
notes, comments and sharing: no keys, passwords or control panel. Admins see and revoke everyone's keys (control
panel, API keys). How to use one, with examples: [docs/API.md](docs/API.md).

## Building it yourself

    docker build -t fileflop .                     # the image, for this computer's platform
    cargo test                                     # the tests
    scripts/web.sh && cargo run -p fileflop-server # without Docker: the page, then the server on port 8080

More in [docs/DEVELOPING.md](docs/DEVELOPING.md).

## Credits

Fonts, built in from `assets/fonts`, each under the SIL Open Font License 1.1 (texts beside them):
Sora (The Sora Project Authors), Manrope (The Manrope Project Authors), JetBrains Mono (The JetBrains Mono
Project Authors). Rust crates: see the `Cargo.toml` files (eframe/egui, image, zip, tiny_http, argon2, suppaftp, smb, roxmltree, ureq, ldap3, lettre and others, under
their MIT/Apache licences). The image carries the WordCraft, GridCraft, DeckCraft and PdfCraft web editors and their
command-line programs under their own licences (see [THIRD-PARTY.md](THIRD-PARTY.md)).

The logo is a picture for each theme (`assets/brand/<theme>/app-icon-192.png`, shown in the colours of the theme
in use); `assets/fileflop-logo.png` is a copy of Fileflop Night's. The tab icons are in `assets/brand/tab/`.

## Licence

Apache License 2.0, see [LICENSE](LICENSE). Third-party components: [THIRD-PARTY.md](THIRD-PARTY.md).
