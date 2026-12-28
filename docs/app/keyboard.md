# Keyboard

The R1 as a computer's wireless keyboard: the owner talks, and the words are typed where the computer's cursor is. The computer needs no program for it, as it sees a Bluetooth keyboard named `Rabbit R1`. Code: `r1_funcore::domain::keyboard` and `r1_funcore::hw::bluetooth`, the page in `ui::touch::computer`, the thread in `r1-impshell`'s `keyboard`.

## The page

It is the fourth column of [Touch](touch.md), to the right of Chats. Without a computer it offers `Pair a computer`. With one:

| Part | Does |
|---|---|
| the program at the top | leads to the others, see below |
| `Talk` | listens without a hold; a tap at the foot ends it and types what was said |
| `Enter`, `Escape` | press that key |
| a finger held anywhere, or the button held | records, and types on letting go; sliding up first throws it away |
| `Type it again` | types the last words once more; `Type it now` where the computer was not there to take them |

Gemini writes the words down, as in a chat ([Services](services.md)). Words that follow one another are kept apart by a space, until a key is pressed.

## Before the computer is there

The page listens as soon as a computer is paired, connected or not. What is said too early is typed by itself where the computer comes within 30 seconds (`LATE_NS`), the program's keys around it; after that `Type it now` does it, as the cursor may stand elsewhere by then.

## Programs

What is pressed around the words differs by the program on the computer, so each has its own (`Programs`): `Before talking`, pressed as a hold or `Talk` begins, and `After typing`, pressed once the words are typed. Either is up to six steps (`Sequence`), each one key with or without `Cmd`, `Ctrl`, `Option` and `Shift` (`Chord`), or nothing; the program gets 100 ms after each (`REST_NS`). `Just type` is always there and presses neither.

The first is HOFSTAD, the owner's game, where `B` opens the form for feedback. `New` adds one, up to 12; `Change it` sets the chosen one's keys and name or removes it.

- The button pressed too short for a hold presses nothing (`Computer::before_due_ns`).
- Words that wait for the computer are followed by the key when `Type it now` types them; `Type it again` presses none, so that nothing is sent twice.

They lie in `.r1metal/keyboard/programs`: the number of the chosen one or `none`, then a line each with the keys before, the keys after and the name, tabs between them (`cmd k, enter`).

`Pairing and keys` in the settings holds the `Keyboard layout` and `Forget the computer`, which takes a second tap.

## With the screen off

Where a computer is connected or pairs as the screen goes off on the page, by itself, the button or a swipe, it is kept for 30 minutes (`KEPT_NS`): the device sleeps but does not suspend, as the keyboard's part is not off (`Ui::is_keyboard_wanted`). It ends sooner where the computer stays away for 3 minutes (`AWAY_NS`); a connection that breaks for a moment changes nothing. The button lights the screen on the page again; held from the dark, it records from the press (`Ui::press_kept`), and let go at once it does no more than light the screen.

Kept, the processor stays up. The nearest state measured draws 50 mA, with the panel lit up but its light off ([Power](../hardware/power.md#draw)): so about 25 mAh for the whole 30 minutes, 2.5 % of a 1000 mAh cell, against 1.8 mAh suspended. The blanked panel lowers it and the chip's connection raises it, neither measured.
Not: the computer kept through a suspend, which the chip may be able to and nobody has tried on the R1.

## Layout

A keyboard sends which key goes down, and the computer decides what that key writes, so the device must know the layout the computer reads by (`Layout`): `US`, or `US International`, where quotes, the grave accent, the tilde and the circumflex wait for the next key and get a space after them. Letters with a mark are typed with it on `US International` and without it on `US`. Typographic quotes and dashes become plain ones.

## Pairing

The device can neither show nor take a number for the computer to compare, so pairing proves nothing about who pairs. What guards it:

- It pairs only for two minutes after the owner asked (`PAIRING_NS`), and with one computer. A new pairing needs the old one forgotten.
- A computer it is not paired with is disconnected, and what is typed goes only over an encrypted connection to the paired one.
- The chip is on only while the page shows, and behind a dark screen as below.

The pairing's keys lie in `.r1metal/keyboard/bond`, the layout in `.r1metal/keyboard/layout`. After `Forget the computer`, `Rabbit R1` has to be removed in the computer's Bluetooth settings too before it pairs again.

## The way to the computer

1. `open_bluetooth` opens `/dev/stpbt`, which powers the chip's Bluetooth; the radio's setup is shared, as WiFi and Bluetooth are one chip ([WiFi](../hardware/wifi.md)).
2. The thread hands every packet between that node and `/dev/vhci`, by which the kernel's own Bluetooth takes the chip for a controller.
   Linux 4.19 gives a chip up, and tells nobody, where it refuses one of the some forty commands of its start. So until the keyboard shows, a refusal is logged (`the chip answers command 0x0c45 with status 0x01`) and told to the kernel as done (`hci::empty_answer`). Where the kernel does not get to know the chip within 15 s, the log names the last command it was given and the last one it answered.
   Linux 4.19 also asks a computer that connects what it can do, where the chip claims to know how, and holds back all the computer says until the chip brings the answer. The R1's chip seems never to bring it, so the claim is taken out of what the chip tells of itself (`hci::keep_from_asking`).
3. Over the kernel's management socket it sets the name, the kept keys and what computers see (`hw::bluetooth::mgmt`).
4. The computer connects over Bluetooth Low Energy and reads the services: a keyboard, its battery and its name (`hw::bluetooth::att`). Each stroke is a report of the keys that are down (`hw::bluetooth::keys`).
   A computer with a changing address, as a Mac has, tells its identity first and its key after that; only the key ends the pairing.

   The next report goes once the chip says that it sent the last one, a computer that connected takes the first one after asking nothing for 0.7 s (`SETTLE_NS`), and the log tells how long a text took (`typed by 210 reports in 3681 ms`).
5. Where the connection breaks in the middle of a text, the rest is typed over the next one, the report first that the chip did not send, for up to 10 s (`RESUME_NS`). The computer may be back before the chip gives the old connection up, so its end counts only by the chip's number for the newest one (`Session::follow_connection`).

`Session` decides all of it without a clock or a file of its own: the thread tells it what came in and does the `Step` it answers. On the way off it stops showing itself first, so that the computer does not come back in the meantime.

## Proof

A simulation ran the real thread against BlueZ's emulated controllers: a second Linux with BlueZ found the device, paired, received the typed text with every character right, came back by itself after the keyboard was off and on, and was forgotten. It ran on the R1's kernel version too, with a chip that refuses commands of its start. The second Linux hid its address as a Mac does, and the chip never brought what a computer can do.

On the R1 (28 December 2026, build 36) the chip refuses command 0x0c77, the kernel gets to know it all the same, and a Mac finds the R1 and connects. Its first message then got no answer, and it left after 30 s. The simulation does the same where the chip stays silent about what the computer can do. Since that is not asked (build 38), macOS pairs and takes short texts.

Four texts of 177 to 393 characters broke the connection there: after 90 to 192 reports, one every 8 ms and two in each of the 15 ms the Mac listens by, the Mac hung up as a report's encryption did not check out (`MIC failure`). It was back within 2 s, and the device took the old connection's end, 2 s late, for the new one's and hung up in turn. What breaks the encryption is not known; that one report at a time keeps it whole is not proven. The simulation breaks the connection the same way every 80 reports, and 198 characters arrive as they were.

From a connection until the computer takes keys, the log tells of up to 200 packets (`from the chip: 7 bytes, channel 4, message 0x02`): their kind and length, never what is in them. Channel 4 is the keyboard's, channel 6 the pairing's.
