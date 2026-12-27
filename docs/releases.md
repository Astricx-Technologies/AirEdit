# Building and verifying AirEdit releases

The [Desktop workflow](../.github/workflows/desktop.yml) runs formatting, Clippy, tests and a debug launch and recovery check on Linux, macOS and Windows. Pull requests have read-only source access. The workflow cannot publish a release. Manual runs default to verification only. The installer option runs only on the main branch.

## Protect the main branch

The [ruleset](../.github/main-rules.json) is a template. A file in Git alone cannot enforce it. Before accepting contributions, apply it to the default branch on GitHub and confirm that direct pushes, force pushes and deletion are blocked, with no bypass roles. Check that [the named owner](../.github/CODEOWNERS) has write access and that GitHub requests their review. Require successful Desktop checks for all three systems once they have run. Verify that a new push dismisses the previous approval.

The sole code owner cannot approve their own pull request. Their changes stay pending until another authorized maintainer joins the owner list and can review them.

## Prepare a release

1. Review the [change log](../CHANGELOG.md), installation requirements and [privacy notes](../SECURITY.md). Keep the package version, Windows resources and macOS bundle version in sync. Confirm which architectures the runners actually build.
2. In GitHub, select **Actions → Desktop → Run workflow** on `main`. Once authorized, select **Prepare installers for manual testing from main** and record the run’s full commit ID.
3. After all three jobs succeed, download the combined **AirEdit-<commit>** artifact and extract it in an empty folder. Keep the standalone installers and `SHA256SUMS.txt` together. Actions artifacts expire and are for maintainer checks.
4. Test each installer on a clean desktop. Verify launch, Open With, a non-ASCII filename, save, relaunch and recovery, private tabs, shortcut labels, comparison and uninstall. Record any platform that was unavailable. Block the release if packaging, integrity or data safety checks fail.

| Platform | Installer | Additional checks |
| --- | --- | --- |
| macOS on Apple silicon | `AirEdit-macOS-arm64.dmg` | Verify the disk image and bundle signature. Check that dragging into Applications works. |
| Windows x64 | `AirEdit-Windows-x64-Setup.exe` | Check the per-user installation, Start menu, Open with and uninstall. |
| Windows x64 portable | `AirEdit-Windows-x64-Portable.zip` | Extract the ZIP, open the top-level AirEdit.exe, then close, move the folder and verify session recovery. |
| Linux x86-64 | `AirEdit-Linux-amd64.deb` | Check package dependencies on a compatible Debian or Ubuntu desktop, the menu entry and X11 or XWayland launch. |

### Package the Windows Portable ZIP

The [portable workflow](../.github/workflows/portable.yml) verifies the 1.0.0 installer and notices against their published digests, extracts the editor and checks its SHA-256. It builds the launcher with x64 MSVC Rust and windres. The launcher sets a private profile path for the child process. It never installs files or changes the parent environment.

To reproduce the archive on Windows from the repository root, use a fresh staging directory and the verified editor and notices.

```powershell
./packaging/windows/portable.ps1 -Editor payload/AirEdit.exe -Notices LICENSES.txt
./packaging/windows/check-portable.ps1
```

The check uses a temporary directory under `RUNNER_TEMP`. For another release, update the version and pinned digests before packaging. Include the ZIP itself in the published checksums.

## Check the file you downloaded

Use the command for your platform in the download folder. Match the entire digest for the same filename on the release page. Stop if the values differ. A checksum can detect a damaged or mismatched download. Publisher signing is a separate check.

```sh
# macOS
shasum -a 256 AirEdit-macOS-arm64.dmg
# Linux
sha256sum AirEdit-Linux-amd64.deb
```

```powershell
Get-FileHash -Algorithm SHA256 .\AirEdit-Windows-x64-Setup.exe
Get-FileHash -Algorithm SHA256 .\AirEdit-Windows-x64-Portable.zip
```

## Publish through the GitHub website

Only proceed after the release is approved. Open **Releases → Draft a new release**. Create a new tag such as `v1.0.0` at the tested commit. Compare its full ID against the workflow run. Keep preview tags separate and mark previews as pre-releases. Verify signing and notarization status for the actual downloads before describing them to users.

Remove the unreleased label from the draft heading and check that the download table matches the attached files. Copy the matching [release notes](../CHANGELOG.md), including limits and signing status. Attach the three installers, Portable ZIP, AppImage, `LICENSES.txt` and `SHA256SUMS.txt` individually. Check the preview and save the draft until sign-off. If any binary changes after signing or testing, repeat verification and regenerate the checksums.

Once approved and published, verify all seven assets in a signed-out browser. Check the release notes and download links from the product page before deploying it. Keep older published tags intact. Give a corrected build a new tag.
