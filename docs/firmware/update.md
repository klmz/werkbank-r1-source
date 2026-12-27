# Update

The firmware's update over the network: what the builds publish, how the device fetches, checks and writes it, and what happens where the new build does not start.

| Part | File |
|---|---|
| The release's format, its checks, when it is looked for (`Release`, `Trail`, `State`) | `crates/funcore/src/domain/update.rs` |
| The slot control block (`close`, `activate`) | `crates/funcore/src/hw/slots.rs` |
| The `update` thread (`Updater`) | `crates/impshell/src/update.rs` |
| The write to the slot not running (`write_spare`) | `crates/impshell/src/storage/slots.rs` |
| Signing | `scripts/signupdate.py` |
| Building and publishing | `.github/workflows/firmware.yml` |

## The release

A build of the branch `werkbank` that passes its checks is published as the release `build-N` of `klmz/werkbank-r1-source`, where N is the count of the commits in its history. The kernel tells the same number in `/proc/version` (`#N`, [Kernel](../hardware/kernel.md)), by which the device knows the build it runs. `boot.img`, `dtbo.img` and `vbmeta.img` are the images `r1 flash` writes; `update.txt` names them:

```
signature <128 hex digits>
werkbank-r1 update 1
build N
vbmeta <bytes> <SHA-256>
dtbo <bytes> <SHA-256>
boot <bytes> <SHA-256>
```

The first line is the Ed25519 signature of every byte behind it. The private key is the repository's secret `R1_UPDATE_KEY`, 32 random bytes in hex. The workflow writes its public half into `crates/funcore/assets/update/key.txt` before it builds; the file kept in git is all noughts, which counts as no key, so a build made elsewhere takes no updates. A device takes only what is signed by the key it was built with: with that key lost or changed, the next build is flashed by cable.

## On the device

`AUTO UPDATE` under `SETTINGS`, on on a new device, switches it. While the device is awake, a look is due once the settings count, 6 hours after one that ended and 15 minutes after one that failed; off and on again looks at once. A look under way keeps the device from suspending and the radio from its rest.

1. `update.txt` of the newest release is fetched over HTTPS and refused unless it is signed. A build that is not newer than the one running ends the look.
2. The images are fetched into memory, and each is held to its length and its SHA-256.
3. The slot not running is closed in the slot control block, so that the bootloader never chooses a slot half written.
4. `vbmeta`, `dtbo` and `boot` of that slot are written and synced.
5. That slot is made the active one, with six tries and not yet successful. The slot that runs keeps its images and comes second.

The device never restarts by itself, as it asks for the passphrase at every start: the line tells `BUILD N, REBOOT TO RUN IT`, and the build runs from the next start, whatever brings it.

A build that starts is marked successful ([Boot](../hardware/boot.md#ab-slots)). One that does not get so far uses up its tries, and the bootloader falls back to the slot behind it; that is how AOSP's control block is meant to be read, and is not yet proven on an R1. The mark comes before the interface has shown itself useful: a build that starts and then misbehaves is left by `r1 flash` over a cable.
