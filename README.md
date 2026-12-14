# Picbook

> Minimal image and comic book viewer

[![Rust: Crates.io](https://img.shields.io/badge/dynamic/json?url=https://crates.io/api/v1/crates/picbook&query=$.crate.max_stable_version&prefix=v&label=crates.io&logo=rust&logoColor=white&color=orange)](https://crates.io/crates/picbook)
[![AUR: version](https://img.shields.io/aur/version/picbook-bin?logo=archlinux&logoColor=white)](https://aur.archlinux.org/packages/picbook-bin)
[![GitHub: Release](https://img.shields.io/github/v/release/deadnews/picbook?logo=github&logoColor=white)](https://github.com/deadnews/picbook/releases/latest)
[![CI: Main](https://img.shields.io/github/actions/workflow/status/deadnews/picbook/main.yml?branch=main&logo=github&logoColor=white&label=main)](https://github.com/deadnews/picbook)
[![CI: Coverage](https://img.shields.io/endpoint?url=https://raw.githubusercontent.com/deadnews/picbook/refs/heads/badges/coverage.json)](https://github.com/deadnews/picbook)

**[Installation](#installation)** • **[Usage](#usage)** • **[Controls](#controls)** • **[Key handler](#key-handler)**

## Installation

```sh
# AUR
yay -S picbook-bin
```

## Usage

```sh
picbook image.png   # its folder and subfolders, from this image
picbook folder/     # the folder and subfolders
picbook book.cbz    # the archive
picbook             # the empty window, with the recent list
```

- Formats: PNG, JPEG, WebP, JPEG XL, BMP, TIFF; archives: `.cbz`, `.zip`.
  - GIFs and videos are skipped; animated WebP shows its first frame.
- Folders open in single mode, archives in strip mode.
- Image info lives in the window title: `[3/5] 1907 x 404 - 196.0 KiB - name.png`.
- Images smaller than the window are zoomed in up to 4x.
- Remembered between runs:
  - the last page in each folder and archive
  - window size and mode, separately for folders and archives
  - the last 10 folders and archives, listed in the empty window

## Controls

| key                       | action                                                |
| :------------------------ | :---------------------------------------------------- |
| mouse forward / back      | next / previous page                                  |
| `Right` / `Left`          | next / previous page                                  |
| `Home` / `End`            | first / last page                                     |
| `m`                       | toggle single / strip mode                            |
| `f`                       | toggle fullscreen                                     |
| `o`                       | open a file                                           |
| `1`–`9`, `0`              | open a recent folder or archive from the empty window |
| `Ctrl` + `Delete`         | move the page to the trash                            |
| `Ctrl` + `Right` / `Left` | next / previous folder or archive                     |
| `x` then a letter         | run the key handler                                   |
| `Esc`                     | back to the empty window, then quit                   |
| `q`                       | quit                                                  |

- Trashing an archive page trashes the whole archive and opens the next one in its folder.

### Single mode

| key                   | action                  |
| :-------------------- | :---------------------- |
| wheel                 | next / previous page    |
| `Space`, `PageDown`   | next page               |
| `Backspace`, `PageUp` | previous page           |
| `Ctrl` + wheel        | zoom at the cursor      |
| drag                  | move a zoomed-in page   |
| `=`                   | toggle fit / 1:1 pixels |
| `Ctrl` + `r`          | rotate clockwise        |

- 1:1 is one image pixel per physical screen pixel, whatever the display scale.

### Strip mode

| key                   | action                    |
| :-------------------- | :------------------------ |
| wheel                 | scroll                    |
| `Space`, `PageDown`   | scroll down a screen      |
| `Backspace`, `PageUp` | scroll up a screen        |
| `g`                   | toggle gaps between pages |

## Key handler

`x` followed by a letter `a`–`z` runs the key handler, with the letter as its argument
and the page in its environment. The handler is an executable script in the config folder:

- Linux: `~/.config/picbook/key-handler`
- macOS: `~/Library/Application Support/picbook/key-handler`
- Windows: `%APPDATA%\picbook\key-handler.cmd`

| variable                    | value                                               |
| :-------------------------- | :-------------------------------------------------- |
| `PICBOOK_ARCHIVE`           | archive path; archives only                         |
| `PICBOOK_ARCHIVE_NAME`      | archive file name without extension; archives only  |
| `PICBOOK_ARCHIVE_ENTRY`     | page entry in the archive, as stored; archives only |
| `PICBOOK_IMAGE`             | image path; folders only                            |
| `PICBOOK_PAGE_NAME`         | page file name                                      |
| `PICBOOK_PAGE`              | current page number                                 |
| `PICBOOK_LAST_VISIBLE_PAGE` | number of the last page at least partly on screen   |
| `PICBOOK_PAGE_COUNT`        | page count                                          |

- `x` waits a second for the letter.
- One handler runs at a time, in the background, until its script exits.
- The first line of its output shows as a message; when it fails, the first line of its errors.
- A file the handler removes is handled as after `Ctrl` + `Delete`;
  an archive it rewrites reopens at the same spot.

An example that saves the archive page to `~/downloads` on `x` `s`:

```sh
#!/bin/sh
case $1 in
  s)
    dest=~/downloads/"$PICBOOK_ARCHIVE_NAME - $PICBOOK_PAGE_NAME"
    7z e -so -spd "$PICBOOK_ARCHIVE" "$PICBOOK_ARCHIVE_ENTRY" >"$dest" && echo "saved $dest"
    ;;
esac
```
