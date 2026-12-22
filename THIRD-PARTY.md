# Third-party notices

Fileflop is licensed under the Apache License 2.0 (see `LICENSE`). Special thanks to the third-party components it's
built with and works with. Their notices are here and in the files named below; in the image they are in
`/usr/share/doc/fileflop/`.

## Fonts

Built into Fileflop from `assets/fonts`, each under the SIL Open Font License 1.1 (in the image: `licenses/`):

| Font | Licence file |
|---|---|
| Sora (The Sora Project Authors) | `OFL-Sora.txt` |
| Manrope (The Manrope Project Authors) | `OFL-Manrope.txt` |
| JetBrains Mono (The JetBrains Mono Project Authors) | `OFL-JetBrainsMono.txt` |

## stl-thumb

3D model thumbnails are drawn by Fileflop's own code with the camera, light, colours and shading of
[stl-thumb](https://github.com/unlimitedbacon/stl-thumb) 0.4.0 (MIT License).
No stl-thumb code is included.

## The Scratchpad's way of typing together

How edits from several browsers are fitted together follows [Rustpad](https://github.com/ekzhang/rustpad) (MIT
License): each edit carries the revision it was made on, and the server fits it over the edits that came in
meanwhile, using the `operational-transform` library (MIT License). No Rustpad code is included; Fileflop's own
server and page were written anew for it.

## Programs in the image

The image is based on Debian and holds these programs from Debian's own packages, unchanged, which Fileflop starts
to make thumbnails. Their licences are in the image under `/usr/share/doc/<package>/copyright`.

| Program | Used for | Licence |
|---|---|---|
| FFmpeg | Videos | LGPL-2.1+ / GPL-2+ (Debian's build) |
| Ghostscript | PDFs | AGPL-3.0 |
| ImageMagick | Pictures, PDFs | ImageMagick License |
| libvips (`vipsthumbnail`) | Pictures | LGPL-2.1+ |
| LibreOffice | Office documents (left out with `WITH_OFFICE=0`) | MPL-2.0 |
| tini | Starting Fileflop in the container | MIT |

## Editors in the image

The image carries four web editors as their releases publish them (pinned by SHA-256 in `editors.lock`), with the big
files packed for sending and the sample web server settings left out. "Edit in …" opens them in the browser. Each is under its own licences; their licence files, notices and attributions
(of the libraries and fonts they hold) are in the image under `/usr/share/doc/fileflop/editors/<name>/`.

| Editor | Version | Opens | Licence |
|---|---|---|---|
| [WordCraft](https://github.com/storytold/wordcraft) | 0.21.0 | Word and OpenDocument texts | MIT or Apache-2.0 |
| [GridCraft](https://github.com/storytold/gridcraft) | 0.20.0 | Spreadsheets | MIT or Apache-2.0 |
| [DeckCraft](https://github.com/storytold/deckcraft) | 0.20.0 | Presentations | MIT or Apache-2.0 |
| [PdfCraft](https://github.com/storytold/pdfcraft) | 0.23.2 | PDFs | MIT or Apache-2.0 |

The image also carries the command-line programs of the same four, of the same versions (pinned by SHA-256 for each
platform in `crafts.lock`), with which agents work inside documents: `/usr/share/fileflop/crafts/<name>-cli`, as their releases
publish them and under the same licences. Each one's licence files, notices and attributions, as its own package has them,
are in `/usr/share/doc/fileflop/crafts/<name>/`.

## Libraries

The Rust libraries Fileflop is built with are listed with their licences in `THIRD-PARTY-LIBRARIES.txt`, made by
`cargo about` for each release (in the image next to this file). See `Cargo.toml` for the list.
