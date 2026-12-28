# Installing werkbank-r1 for the first time

For a Rabbit R1 with an **unlocked bootloader** that runs a custom Android such as CipherOS or LineageOS, and a Mac. Every later version installs itself over Wi-Fi, so this is the only time you need the cable, unless something goes wrong.

> [!WARNING]
> **Step 4 erases everything on the R1.** Copy off what you want to keep first. This route follows the flasher's code and documents; it has not been tried from a custom Android yet. Flashing always carries some risk.

You need:
- a USB-C cable that carries **data**. A cable that only charges looks exactly like a dead R1.
- about 3 GB free on the Mac
- an R1 that is well charged
- about an hour, most of it waiting

## 1. Make the signing key (once)

The R1 only installs updates signed with your key. On the Mac:

```sh
openssl rand -hex 32
```

Copy the result to [the repository's secrets](https://github.com/klmz/werkbank-r1-source/settings/secrets/actions): **New repository secret**, name `R1_UPDATE_KEY`, paste, **Add secret**. Put it nowhere else. If it is ever lost, make a new one and flash once more by cable.

## 2. Build the firmware

1. Open [the firmware builds](https://github.com/klmz/werkbank-r1-source/actions/workflows/firmware.yml).
2. Click the newest run, then **Re-run all jobs**.
3. Wait until it is green, about 25 minutes. The `release` job must be green too, not skipped: skipped means that the key of step 1 is missing.

The build is now on [the releases page](https://github.com/klmz/werkbank-r1-source/releases/latest). Steps 3 and 4 can be done while you wait.

## 3. Get the tools

```sh
mkdir -p ~/r1 && cd ~/r1
curl -fL -o r1 https://github.com/nesdeq/r1metal-rabbit-r1/releases/latest/download/r1-macos
chmod +x r1 && xattr -c r1
./r1 --version
```

Then set **System Settings > Privacy & Security > Allow accessories to connect** to **Automatically When Unlocked**. Otherwise macOS asks too late, and the R1 is gone again. You can set it back afterwards.

## 4. Put Rabbit's own firmware back first

The R1 has two slots, and the installer only writes the one not in use. After a custom Android nobody knows what is in that slot. This step fills both with firmware that belongs together, and proves that your way back works.

```sh
cd ~/r1
curl -fLO https://github.com/rabbit-hmi-oss/firmware/releases/download/v0.8.293/rabbit_OS_v0.8.293.zip
echo "f6c28b221a91055ec5e44ab0ac0ee59c7e6b52fac12ad08f2bb23c8f0551c6c0  rabbit_OS_v0.8.293.zip" | shasum -a 256 -c
unzip -q rabbit_OS_v0.8.293.zip -x '__MACOSX/*'
```

The second line must say `OK`. Then:

1. Turn the R1 **off** and unplug it.
2. Run this, and wait until it says `waiting for the R1`:
   ```sh
   ./r1 stock rabbit_OS_v0.8.293_20250516110545
   ```
3. Plug the R1 in. Leave the cable alone until it says `done`.

The R1 starts Rabbit OS. An orange notice about an unlocked device for five seconds is normal. Do not set anything up and do not let it update: go on to step 5.

## 5. Install werkbank-r1

Step 2 must be green by now.

```sh
cd ~/r1
base=https://github.com/klmz/werkbank-r1-source/releases/latest/download
curl -fLO $base/boot.img -fLO $base/dtbo.img -fLO $base/vbmeta.img -fLO $base/SHA256SUMS
shasum -a 256 -c SHA256SUMS
```

All three must say `OK`. Then:

1. Unplug the R1, then turn it **off**: in Rabbit OS, its setup screen included, press the side button **8 times quickly**.
2. Run this, and wait until it says `waiting for the R1`:
   ```sh
   ./r1 flash boot.img --overlay dtbo.img
   ```
3. Plug the R1 in.
4. It asks for a Claude key and a Gemini key. **Press Enter** at each to go without: you can scan them on the R1 later.
5. Leave the cable alone until it says `done`.

## 6. Set up the R1

1. Choose a passphrase of 6 to 12 characters and type it again. The R1 asks for it at every start. **Nothing recovers a lost one**; you would have to erase the R1.
2. A window asks for a Claude key. Choose **WIFI** there and join your network, swipe in from the left to come back, then choose **GO ON WITHOUT**. The R1 asks again at every start until it has both keys.
3. Charge it to full once. Until then the battery shows no level.

The wheel scrolls, the side button opens. Swipe in from the left to go back, down from the top to go home.

## 7. Check that it works

With the R1 on and plugged in:

```sh
./r1 sh ping
```

It answers `pong`. On the R1, **SETTINGS > AUTO UPDATE** should say `UP TO DATE` within a minute.

| It says | Meaning |
|---|---|
| `UP TO DATE` | Done. Put the cable away. |
| `NOT REACHED, TRIES AGAIN` | No Wi-Fi. Check it, then switch AUTO UPDATE off and on. |
| `NO KEY IN THIS BUILD` | The build was made without the key of step 1. Do steps 2 and 5 again. |
| `BUILD N, REBOOT TO RUN IT` | A newer build is ready: **SETTINGS > POWER > REBOOT**. |

## When something goes wrong

- **Nothing happens after plugging in.** Try another cable first. Then check the accessories setting of step 3, and that the R1 was really off.
- **`r1` does not see it in time.** Unplug, turn the R1 off, run the command again, and only then plug it in. The R1 listens for about 2.5 seconds.
- **`the bootloader does not allow this R1 to be unlocked`.** Nothing was changed. The unlock has to be allowed from Rabbit OS while it is online: [Rabbit's guide](https://www.rabbit.tech/support/article/unlock-bootloader-rabbit-r1).
- **It does not start any more.** Do step 4 again. It works whatever the slots hold, as long as the R1 still answers when it is plugged in.
- **You want your old Android back.** Do step 4, then install that Android as you did before.

How updates work after this: [docs/firmware/update.md](docs/firmware/update.md).

## The two keys

The R1 thinks with Claude and listens, speaks, interprets and draws with Gemini. It keeps a key of yours to each, and asks for them one after the other in its **API KEYS** window (later under **COST**, **SET THE API KEYS**):

1. Make a key at each service: Claude's begins with `sk-ant-`, Gemini's with `AIza` or `AQ.`.
2. Show each as a QR code on a screen, made on your own computer: `./r1 key --qr`, or `qrencode -t ANSIUTF8` and paste the key. Don't use a website for it: it would have your key.
3. On the R1: **SCAN QR CODE**. It asks the service whether the key works, which costs nothing, and keeps it.

Without Claude's key the robot, summaries and news don't work; without Gemini's there is no speech, no translator and no pictures. The rest does.

## The werkbank look

**SETTINGS**, **THEMES**, **WERKBANK**. Tap a line to open it, draw a finger up for the next page; the wheel and the button work as before.

## Home Assistant

In Home Assistant: *Settings → Devices & services → Miniem → Configure*. It makes a token and shows it with the address as one QR code. On the R1: **HOUSE**, **SCAN QR CODE**. Don't share a picture of that code: whoever has it is in your Home Assistant as you.

### The R1 as a remote

1. In Home Assistant: *Settings → Dashboards → Add dashboard*, titled `R1`. A dashboard whose address or title begins with `r1` is found by itself; any other is chosen on the R1, on the last line of **REMOTE**.
2. Fill it with the ordinary editor: tile, button, entity and entities cards, under headings. What changes there shows on the R1 at once.
3. On the R1: **SETTINGS**, **START SCREEN**, turn to **REMOTE**, click. It starts there, and wakes there after two minutes asleep.

A click or a tap switches. Holding the button, or a finger, on a lamp, a blind, a thermostat or a volume gives the wheel to its value; a click ends that. A lock or a garage door opens on a second click.
