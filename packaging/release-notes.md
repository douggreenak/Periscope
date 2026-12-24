A fast photo and video viewer with a native interface on each system.

## Which file

| System | File |
|---|---|
| Windows 10 1809 or later | `…-windows-x64-setup.exe`, or the `.zip` to run without installing |
| macOS 13 or later, Intel and Apple silicon | `…-macos-universal.dmg` |
| Ubuntu 24.04 or later, Debian 13 | `…_amd64.deb`: `sudo apt install ./periscope_*.deb` |
| Other Linux with GTK 4.14 and libadwaita 1.5 | `…-linux-x86_64.tar.gz` |

`SHA256SUMS.txt` lists checksums.

## Updating

From this version on, Periscope offers new releases itself and installs them when
you choose **Update**. Coming from 0.2.0 or earlier, download this one by hand.

## These builds are not signed

- **Windows** shows "Windows protected your PC": choose *More info*, then *Run anyway*.
- **macOS** says it cannot check the app: after the first attempt, open
  *System Settings → Privacy & Security* and choose *Open Anyway*.

## Licence

GPL-3.0-or-later, with a linking exception for Microsoft's libraries. The source for this release is the tagged commit.
