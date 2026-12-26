# Encrypted files

Fileflop can encrypt the files it keeps, with one key for the whole server. This page says what that protects, how
to switch it on, and how the files are written, so they can be read back without Fileflop.

It covers people's files everywhere: Fileflop's own storage (My files, shared sections), mounted folders and NFS
shares, FTP servers, S3 buckets and SMB shares. It is switched on per place.

**What Fileflop keeps itself** is encrypted too, whenever the server has a key (whether or not any place is
switched on): the accounts and settings (with the passwords of external storage, the sign-in provider and
e-mail), people's choices, the notes, tags, ratings, stars and comments about files, collections, sharing
links, pads and their earlier versions, the small pictures, and the words kept for searching inside files.
These files keep their names. A server that gets a key later encrypts the ones it kept readable until then when
it starts with the key (the small pictures and the words for searching a little after the start). **So a lost
key also loses the accounts, the pads and the notes, not only the files:** keep a copy of the key elsewhere.
`fileflop --decrypt` opens these files too.

- **A server whose accounts are encrypted doesn't start without the key they were encrypted with**, and says
  so. (Otherwise it would look like a new server, where the first visitor makes the first admin.)
- A file of Fileflop's own that is encrypted and can't be opened is never written over; while a place's notes
  can't be opened, nothing there can be moved to the trash.
- **Stays readable:** the activity log (who did what to which name; never what is in a file), the log of sent
  e-mail (to whom and about what), the picture of the branding, the mark of the
  key in `config/encryption.json` (not the key), and the names of files and folders on the disk. An encrypted
  volume under `/data` covers those.
- When the server can open encrypted files but has no key to encrypt with (only earlier keys), it keeps no
  small pictures of them and doesn't read their words for searching.

- **Search by meaning** (when an admin set it up) leaves out encrypted places, and pads while the server has a key. With
  "Also what is kept encrypted" ticked their text is sent to the embedding server, readable for whoever runs that one.

## What it protects

Whoever reads the storage directly (its owner, someone with a copy or a backup of it) sees the names of files and
folders, roughly how big they are and when they changed. They can't read what is in a file.

It doesn't protect against whoever runs the Fileflop server: the key is there. And other programs that read the
same storage see unreadable files.

**Without the key the files are lost.** Keep a copy of the key somewhere other than the storage and the server.

## Switching it on

1. Make a key, once: `openssl rand -base64 32 > fileflop.key`. A key is 32 random bytes written as base64; a
   password or a sentence is refused.
2. Give it to the server as a secret file: `FILEFLOP_ENCRYPTION_KEY_FILE=/run/secrets/fileflop-key`. A file that
   is named but can't be read, or holds no key, stops the start.
3. Switch it on per place: on the control panel's Encryption page (an On/Off switch for every place), or in the
   environment. What the environment says is shown on that page and can't be changed there. A section or a mount
   that is made by the environment has the page's switch as long as its `_ENCRYPT` isn't set.
   The page's switch does the whole job, after a question: On also encrypts the files that are there now, Off
   makes the encrypted ones readable again (one by one, in the background; FTP, S3 and SMB storage can't be gone
   through, so there only new files change). A switch of the environment only says what happens to new files;
   what was there is turned with "Encrypt what is here now" or "Decrypt everything here" on the page.
   A shared section whose folder is inside a mounted folder is listed under that storage: while the storage is
   switched on the section is encrypted with it; while it is off, the section has a switch of its own.
   - `FILEFLOP_ENCRYPT_FILES=1`: Fileflop's own storage, that is everyone's My files and the shared sections it
     keeps itself (under `/data/homes` and `/data/sections`).
   - `FILEFLOP_SECTION_<n>_ENCRYPT=1`: a shared section with a folder of its own.
   - `FILEFLOP_MOUNT_<n>_ENCRYPT=1`, or "Encrypt what Fileflop puts there" when an admin adds it on External
     storage: a mounted folder, NFS share, FTP server, S3 bucket or SMB share.

From then on every file put there is encrypted first, as it arrives: an upload, a save from an editor or a file
unpacked from a zip file is never written to the server's disk readable. (One exception: a file fetched from
FTP, S3 or SMB storage that isn't encrypted passes through the server's scratch space as it is there.) On the storage it has `.ffenc` after its name; in Fileflop it has its own name and size. Files that
were there before stay as they are and keep working. Sending a file again replaces a readable one of that name
with an encrypted one.

- Only an admin or the environment switches it on. Storage a member added themselves is never opened with the
  server's key.
- `FILEFLOP_MOUNT_<n>_ENCRYPT=read`: nothing new is encrypted, what was encrypted is still opened.
- In the control panel the box can only be ticked when the storage is added. Removing an encrypted storage and
  adding it again without the box shows its encrypted files as unreadable `.ffenc` files: add it with the box
  again (or with `_ENCRYPT=read`) and they open as before.
- A name can't end in `.ffenc` on such a storage.
- Every download, rename and removal there first reads the folder's list, to find the file under its stored
  name: slower in folders with very many files.
- Between an encrypted place and one that isn't, files are encrypted or opened on the way, when they are copied
  or moved. A zip file made in an encrypted place is encrypted itself and holds the files readable; so does a zip
  file that is downloaded or sent through a sharing link. The trash keeps files as they were.
- A file ending in `.ffenc` can't be brought into an encrypted place from one that isn't (copied, moved, unpacked
  from a zip file, uploaded): it would be opened there with the server's key.
- No key, or the wrong one: nothing can be written into an encrypted place. Nothing is ever written readable
  there instead.
- `FILEFLOP_ENCRYPT_FILES` taken away again (it is the page's switch from then on, which starts as Off), or a
  place switched off on the page: nothing new is encrypted, what was encrypted is still opened (the
  same as `read`). So it is for a section or a mount whose `_ENCRYPT` is taken away or set to `0` or `read`:
  Fileflop remembers that the place holds encrypted files, until "Decrypt everything here" (below) has made
  them all readable.
- A file that is there both readable and encrypted under one name (another program put it there, or the server
  stopped between writing one and removing the other): the one changed last is the file.
- Helper programs (for the small pictures of PDF, Office and video files) can't read an encrypted file. They get a
  readable copy in the system's temporary folder, of files up to 300 MB, removed when they are done. Run the
  image with `/tmp` in memory (`--tmpfs /tmp`, or an `emptyDir` with `medium: Memory`) so that copy never
  reaches a disk.
- "Users" on the Encryption page is one switch for everyone's own files, in `/data/homes` and in any other storage.
  Where the storage or section they are in is encrypted, they are too, whatever that switch says. The folder of
  someone who was removed, or was given another one, stays with it as long as it may hold encrypted files.
- Files that already end in `.ffenc` in a folder when it is switched on are taken for encrypted files of this
  server. The Encryption page lists the ones that aren't ("can't be opened"). Look for such files first when
  other people could put files in that folder before.
- In the control panel, External storage and Shared sections show "encrypted" on a place, and the Encryption
  page shows every place, Fileflop's own storage too.
- Fileflop notes which key it was given (a mark made from the key, in `config/encryption.json`; never the key).
  Started with another key by mistake, it says so and encrypts nothing. To change the key on purpose, give the
  new one as `FILEFLOP_ENCRYPTION_KEY_FILE` and the earlier one as `FILEFLOP_ENCRYPTION_OLD_KEY_FILES` (several:
  with commas): new files get the new key, earlier files are still opened. Then see "Changing the key" below.

## What is already there, and changing the key

The control panel's **Encryption** page (admins) shows whether the server has a key and, after "Check
everything", for each place how many files are readable, encrypted, encrypted with an earlier key, or can't be
opened (with some of their names). The places: Fileflop's own storage, each section with a folder of its own,
each mounted folder and NFS share, each with a switch (On: new files there are encrypted; what the environment
set is shown, not changed there); inside a place, each person's own files and each section kept there have a
line of their own. Encrypted FTP, S3 and SMB storage isn't looked into.

- **Encrypt what is here now**, in a place where new files are encrypted: every readable file is encrypted where
  it is, the trash too. **Decrypt everything here**, in a place where new files are no longer encrypted: every
  encrypted file is made readable again. When none is left, the place is an ordinary one again.
- One piece of work at a time, in the background. Each file is written beside the old one and put in its place,
  then the old one goes; the file keeps its date. People can go on working. A file someone saves at that moment
  is left for the next run; so is a name that is there both readable and encrypted.
- It can be stopped, and asked again: what is done is skipped. The same after the server stopped in the middle
  (what a killed run left half-written is tidied up by the next one).
- It needs room for one more copy of the biggest file, and stops when nothing more can be written.
- A file that can't be read or opened is counted and left as it is.
- Encrypting removes the readable file; it doesn't wipe it. Snapshots and backups made before still hold the
  readable copy, and so may the disk until the room is used again.
- **Changing the key.** Start with the new key and the earlier one (above). The page says that the key of before
  is still needed, and offers "Move everything to the new key": only the first 80 bytes of each file are written
  again (the file's own key, locked with the new one), so it is quick and needs no room. What Fileflop keeps
  itself is moved first, the accounts before the rest. When a check of everything finds no file of the earlier
  key, the page says `FILEFLOP_ENCRYPTION_OLD_KEY_FILES` can be taken away. It doesn't say so while a place
  can't be reached, or while encrypted FTP, S3 or SMB storage is connected: files there keep the key they were
  written with until they are saved again, so keep the earlier key for those.
- A server started without an earlier key that is still needed says so at the start.

## Getting files out without a server

The image can decrypt on its own:

```sh
docker run --rm --user "$(id -u)" -v "$PWD:/work" ghcr.io/edicorai/fileflop \
  --decrypt --key-file /work/fileflop.key /work/from-the-storage /work/readable
```

`<from>` is one encrypted file or a folder (with everything in it); `<to>` must not be there yet. In a folder,
files that aren't encrypted are copied as they are. It ends with a count, and with 1 when something wasn't done.

## The format

Everything needed to read a file with any other program. Numbers are big end first.

| Bytes | What |
|---|---|
| 0–7 | `FFENC1\n\0` |
| 8–15 | The key's mark: the first 8 bytes of HMAC-SHA256(key, `fileflop key mark`) |
| 16–31 | A random salt |
| 32–79 | The file's own random 32-byte key, encrypted with AES-256-GCM (16 check bytes at its end). The key for this is HMAC-SHA256(key, `fileflop wrap` + salt), the nonce is twelve zero bytes, and bytes 0–31 are the associated data |
| 80– | The content in blocks of 65536 bytes, each encrypted with AES-256-GCM under the file's own key and followed by its 16 check bytes. The nonce of block *n* (from 0) is three zero bytes, *n* as eight bytes, then one byte: 1 for the last block, 0 for the others |

There is always a last block: an empty file is one empty block, and a content of exactly 65536 bytes is one full
block marked last. So a file that was cut short, had blocks swapped or left out, or had one byte changed is
refused. The length of the content is the file's length, less 80, less 16 for each block.

In Python, with the `cryptography` package:

```python
import hmac, hashlib
from cryptography.hazmat.primitives.ciphers.aead import AESGCM

def decrypt(key: bytes, stored: bytes) -> bytes:
    assert stored[:8] == b"FFENC1\n\0"
    wrap = hmac.new(key, b"fileflop wrap" + stored[16:32], hashlib.sha256).digest()
    file_key = AESGCM(wrap).decrypt(bytes(12), stored[32:80], stored[:32])
    body, out, n = stored[80:], b"", 0
    while True:
        block, body = body[:65552], body[65552:]
        nonce = bytes(3) + n.to_bytes(8, "big") + (b"\x00" if body else b"\x01")
        out += AESGCM(file_key).decrypt(nonce, block, None)
        if not body:
            return out
        n += 1
```

(`key` is the 32 bytes the key file holds as base64.)
