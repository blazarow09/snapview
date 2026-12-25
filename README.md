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

## Install

You need Windows 11 on a 64-bit PC.

1. Download `SnapView-<version>-Setup.exe` from the [latest release](https://github.com/blazarow09/snapview/releases/latest) and run it. It installs for your user account only and does not need administrator rights.
2. The installer is not signed, so Windows may show "Windows protected your PC". Click "More info", then "Run anyway".
3. Leave "Open all pictures with SnapView instead of Photos" ticked to replace Photos.

Windows lets only you change the default app of a file type that already has one. The installer takes the types that have none, then opens Windows Settings at SnapView for the rest. Click a type such as `.jpg`, choose SnapView and click "Set default". You can come back to this list with "Set as default viewer" in the "..." menu.

Uninstall it in Settings > Apps > Installed apps.

## Build

You need a current stable Rust with the MSVC toolchain, and [Inno Setup 6](https://jrsoftware.org/isinfo.php) for the installer.

```powershell
cargo build --release      # target\release\snapview.exe
.\installer\build.ps1      # target\installer\SnapView-<version>-Setup.exe
```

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
| `installer` | The setup program |
| `bench` | Measures the time from launch to pixels on screen |

`cargo test --release` runs the tests. [PRODUCT.md](PRODUCT.md) says what the app is for and [DESIGN.md](DESIGN.md) has the interface rules.

## Known limits

- Sideways text is not recognised.
- A single Bulgarian word whose letters all look Latin, such as "Море", may be read as Latin.
- Saving over a file that has hard links breaks the link.
