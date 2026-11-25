# picui

> Minimal image and comic book viewer

Image info lives in the window title: `[3/5] 1907 x 404 - 196.0 KiB - name.png`.

## Usage

```sh
picui image.png   # the image's folder, recursively, starting at the image
picui folder/     # all images below the folder, recursively
picui book.cbz    # pages of the archive
picui             # empty window: pick a recent book, drop a path on it, or press o
```

- Formats: PNG, JPEG, WebP, JPEG XL, BMP, TIFF; archives: `.cbz`, `.zip`.
  - GIFs and videos are skipped; animated WebP shows its first frame.
  - ICC color profiles are ignored.
- Folders are listed like mpv does: natural order (`2.png` before `10.png`),
  files before subfolders, dotfiles skipped.
- The window reopens at its last size and mode, kept separately for archives and images.
  - By default images open maximized in single mode,
    archives in strip mode, screen-tall at 60% of the screen width.
  - An empty window takes the archive size.
- Images smaller than the window are zoomed in up to 4x.
- The last position in each folder or archive is resumed on reopening it;
  opening an image starts at that image.
- Positions, window sizes, modes, and the gap setting are kept in `~/.local/state/picui/`.
- The empty window lists the last 9 books that still exist.

## Controls

| key                         | action                        |
| :-------------------------- | :---------------------------- |
| wheel                       | next / previous page (single) |
| `Ctrl` + wheel              | zoom at the cursor (single)   |
| drag                        | pan a zoomed page             |
| `Right` `Space` `PageDown`  | next page                     |
| `Left` `Backspace` `PageUp` | previous page                 |
| `Home` `End`                | first / last page             |
| `m`                         | toggle single / strip mode    |
| `g`                         | toggle gaps between pages     |
| `f`                         | toggle fullscreen             |
| `Ctrl` + `r`                | rotate clockwise (single)     |
| `o`                         | open a file                   |
| `1`–`9`                     | open a recent book            |
| `Ctrl` + `Delete`           | move the page to the trash    |
| `Ctrl` + `Right` `Left`     | next / previous archive       |
| `x` then a letter           | run the key handler           |
| `Esc`                       | close the book, then quit     |
| `q`                         | quit                          |

- In strip mode the wheel and the scrollbar scroll.
- The gap setting applies to every book.
- Zoom and rotation reset on page turn; zooming back to or past the fit size snaps to it.
- Trashing an archive page trashes the whole archive and opens the next one in its folder,
  or the previous one if it was the last.
- `Ctrl` + `Right` `Left` step through the archives of the same folder, without wrapping;
  they do nothing while a folder is open.
- There is no built-in save: the [key handler](#key-handler) example saves on `x` `s`.

## Key handler

`x` followed by a letter `a`–`z` runs the key handler, with the letter as its argument
and the page in its environment. The handler is `key-handler` in picui's config folder:
`~/.config/picui/` on Linux, `~/Library/Application Support/picui/` on macOS;
on Windows it is `%APPDATA%\picui\key-handler.cmd`.

| variable                  | value                                               |
| :------------------------ | :-------------------------------------------------- |
| `PICUI_ARCHIVE`           | archive path; archives only                         |
| `PICUI_ARCHIVE_NAME`      | archive file name without extension; archives only  |
| `PICUI_ARCHIVE_ENTRY`     | page entry in the archive, as stored; archives only |
| `PICUI_IMAGE`             | image path; folders only                            |
| `PICUI_PAGE_NAME`         | page file name                                      |
| `PICUI_PAGE`              | current page, 1-based                               |
| `PICUI_LAST_VISIBLE_PAGE` | last page at least partly on screen, 1-based        |
| `PICUI_PAGE_COUNT`        | page count                                          |

- `x` waits a second for the letter.
- One handler runs at a time, in the background, until its script exits;
  programs it leaves running don't hold it.
- The first line of its output shows as a message; when it fails, the first line of its errors.
- An archive or image the handler removes leaves the book as after `Ctrl` + `Delete`;
  an archive it rewrites reopens at the same spot.

An example that saves the archive page to `~/downloads` on `x` `s`:

```sh
#!/bin/sh
case $1 in
  s)
    dest=~/downloads/"$PICUI_ARCHIVE_NAME - $PICUI_PAGE_NAME"
    [ -e "$dest" ] && { echo "already saved $dest"; exit; }
    7z e -so -spd "$PICUI_ARCHIVE" "$PICUI_ARCHIVE_ENTRY" >"$dest"
    [ -s "$dest" ] || { rm -f "$dest"; echo "not saved: $PICUI_ARCHIVE_ENTRY" >&2; exit 1; }
    echo "saved $dest"
    ;;
esac
```
