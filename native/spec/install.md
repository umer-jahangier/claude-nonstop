# Installing, updating and removing the native programs

Step 7. The code is `src/native.js`. The notch with the widget, and the app window, are optional: without them everything works as before, and the page opens in the browser.

## What a release carries

| File | For |
|---|---|
| `claude-nonstop-<version>.tar.gz` | claude-nonstop itself, as before |
| `claude-nonstop-native-<version>-win32-x64.tar.gz` | Windows on Intel and AMD |
| `…-win32-arm64`, `…-darwin-universal`, `…-linux-x64`, `…-linux-arm64` | The others |
| `<each of them>.sig` | Its signature |

- CI builds, tests and packs the programs (`.github/workflows/ci.yml`, `scripts/pack-native.js`). It never sees the release key.
- The publisher signs on their own computer. `scripts/release.js` fetches the archives CI built for exactly that commit, signs them with the same key as claude-nonstop itself, and attaches them. `--check` does everything but publish.
- The signature covers the version, the kind of computer and the file. So an archive for another version or another kind of computer is refused, even though it's signed.

## Where they lie

`~/.claude-nonstop/native/`: both programs, their licences, and `version`. They always have the same path. The Start menu entry, a pin on the taskbar and "Open app" go on working after an update.

Windows doesn't let a running program's file be overwritten, but does let it be renamed. The old file steps aside as `.old-…`, and is deleted once it has ended.

## Putting them in place

`native.ensure()` makes sure the programs belong to the version of claude-nonstop that runs. Setup calls it, so both installers get them. So do the gateway, 12 seconds after it starts, the look for updates, and "Install" in the settings.

1. Nothing to do if `version` is right.
2. Download the archive and its signature. Check the signature before anything is unpacked.
3. Start each new program with `--version`. One that doesn't start here is left out, and the other one is still used. A Linux without WebKitGTK gets the notch and no window, for example.
4. Swap them in. If that fails, the earlier ones are put back.
5. If the notch is on, start the new one with `--replace`: it asks the old one to end, waits for that, and takes its place.

If a download fails, the version that was there keeps working, and the next look for updates tries again.

A copy that runs from its source folder downloads nothing. `CLAUDE_NONSTOP_NATIVE=<folder>` uses a build of your own.

## Starting

The gateway starts the notch, so one thing starts at login. It also starts it when the notch or the widget is switched on. When both are off, the notch program ends by itself, and nothing of it is left running.

A second notch waits two seconds for the first to end, then gives up. This covers switching off and on again quickly.

## Removing

`claude-nonstop uninstall` closes both programs and deletes them, their menu entry, `notch.json`, `notch.log`, `app.log`, `app-window.json` and `app-data`. It deletes the Node.js the installer brought as well. With `--purge` nothing of claude-nonstop is left in its folder.

## What Windows says about programs without a signature of their own

The release signature above is ours. Windows doesn't know it. For Windows, the programs have no publisher.

| How they arrive | What the person sees |
|---|---|
| Through `install.ps1` or an update | Nothing. SmartScreen looks at files marked as coming from the internet. Files that PowerShell or Node.js downloads don't get that mark |
| Downloaded by hand from the release page | "Windows protected your PC", with "More info" and "Run anyway" |
| With Smart App Control on, whichever way they arrive | Blocked, with no way to allow just one program. The notch and the window don't start, and claude-nonstop goes on without them |
| Antivirus | A new, unknown program can be reported by mistake |

Smart App Control is on for some new Windows 11 installations. A certificate that chains to Microsoft's trusted list gets past it. SmartScreen's warning goes away only as the signed releases build up a reputation. Since 2024 the more expensive EV certificate no longer skips that.

### What a certificate would involve

Checked on December 29, 2026.

| Way | Cost | Who | Remarks |
|---|---|---|---|
| Azure Artifact Signing (was Trusted Signing) | About $10 a month | Organisations in the US, Canada, the EU, the UK and eight more countries. Individuals only in the US and Canada | Works from CI, no hardware. Checking who you are takes 1 to 30 business days |
| OV certificate from a certificate authority | $150 to $300 a year | Worldwide | The key has to live in a hardware token or a cloud HSM |
| SignPath Foundation | Free | Open source projects it accepts | The publisher shown is "SignPath Foundation". The project has to be released already, use an OSI licence, build verifiably in CI and approve each release by hand |

Recommendation: apply to SignPath Foundation after the first release with these programs. If it says no, take Azure Artifact Signing where it's available, and an OV certificate elsewhere. Sign in CI, before the archives are packed. Our own signature stays, because the updater trusts only that.

Sources: Microsoft on [signing options](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options), [Smart App Control](https://learn.microsoft.com/en-us/windows/apps/develop/smart-app-control/overview) and [Artifact Signing](https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart); [SignPath's terms](https://signpath.org/terms.html).
