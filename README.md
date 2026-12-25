# SnapView

An image viewer for Windows 11, written in Rust, that replaces the Photos app as the program behind a double-click. It shows a picture in about 150 ms. On the same PC, Photos took 1.1 to 1.5 seconds.

![SnapView showing a picture with the filmstrip open](docs/screenshots/viewer-dark.png)

## What it does

- Reads the text in a picture so you can select and copy it. It uses the OCR languages installed in Windows and has been tuned for English and Bulgarian.
- Steps through the pictures of a folder, with a filmstrip and a slideshow.
- Crops, straightens, rotates, resizes, adjusts, filters and draws on pictures.
- Shows size, date and camera details.
- Prints, shares, sets the wallpaper and deletes to the Recycle Bin.

It opens JPEG, PNG, GIF, BMP, WebP, TIFF, HEIF, AVIF, ICO, JPEG XL and camera raw files. Some of these need the matching codec from the Microsoft Store.

There is no photo library, OneDrive or AI editing.

![Text found in a picture, with two lines selected](docs/screenshots/text-scan.png)

## Build and install

You need Windows 11 and a current stable Rust with the MSVC toolchain.

```powershell
cargo build --release
$folder = "$env:LOCALAPPDATA\Programs\SnapView"
New-Item -ItemType Directory -Force $folder
Copy-Item target\release\snapview.exe $folder
& "$folder\snapview.exe" --register
```

`--register` adds SnapView to "Open with" for the current user. Windows does not let a program make itself the default, so choose "Set as default viewer" in the "..." menu to finish. `--unregister` removes the entries again.

## Shortcuts

| Keys | Action |
| --- | --- |
| Ctrl+T | Scan text |
| Ctrl+A, Ctrl+C | Select all, copy |
| Ctrl+Shift+C | Copy the file path |
| Ctrl+E | Edit |
| Ctrl+S | Save as |
| Ctrl+R, Ctrl+Shift+R | Rotate |
| Ctrl+0 | Fit to window |
| F | Filmstrip |
| F5 | Slideshow |
| F11 | Full screen |
| Alt+Enter | File info |
| Ctrl+O, Ctrl+P, Del | Open, print, delete |

## Code

| Folder | Contents |
| --- | --- |
| `crates/app` | Window, drawing (Direct2D), decoding and the interface |
| `crates/ocr` | Text recognition on top of `Windows.Media.Ocr` |
| `crates/edit` | Edits, and saving with the metadata kept |
| `crates/shell` | Clipboard, printing, sharing, dialogs, registration |
| `crates/pixels` | The picture buffer the other crates share |
| `bench` | Measures the time from launch to pixels on screen |

`cargo test --release` runs the tests. [PRODUCT.md](PRODUCT.md) says what the app is for and [DESIGN.md](DESIGN.md) has the interface rules.

## Known limits

- Sideways text is not recognised.
- A single Bulgarian word whose letters all look Latin, such as "Море", may be read as Latin.
- Saving over a file that has hard links breaks the link.
