# Keyboard

The R1 as a computer's wireless keyboard: the owner talks, and the words are typed where the computer's cursor is. The computer needs no program for it, as it sees a Bluetooth keyboard named `Rabbit R1`. Code: `r1_funcore::domain::keyboard` and `r1_funcore::hw::bluetooth`, the page in `ui::touch::computer`, the thread in `r1-impshell`'s `keyboard`.

## The page

It is the fourth column of [Touch](touch.md), to the right of Chats. Without a computer it offers `Pair a computer`. With one:

| Part | Does |
|---|---|
| `Feedback` | presses `B`, which opens the form for feedback in the owner's game HOFSTAD, and listens; a tap at the foot ends it and types what was said |
| `Enter`, `Escape` | press that key: in HOFSTAD they send the form and close it |
| a finger held anywhere, or the button held | records, and types on letting go; sliding up first throws it away |
| `Type it again` | types the last words once more; `Type it now` where the computer was not there to take them |

Gemini writes the words down, as in a chat ([Services](services.md)). Words that follow one another are kept apart by a space, until a key is pressed.

`Pairing and keys` in the settings holds the `Keyboard layout` and `Forget the computer`, which takes a second tap.

## Layout

A keyboard sends which key goes down, and the computer decides what that key writes, so the device must know the layout the computer reads by (`Layout`): `US`, or `US International`, where quotes, the grave accent, the tilde and the circumflex wait for the next key and get a space after them. Letters with a mark are typed with it on `US International` and without it on `US`. Typographic quotes and dashes become plain ones.

## Pairing

The device can neither show nor take a number for the computer to compare, so pairing proves nothing about who pairs. What guards it:

- It pairs only for two minutes after the owner asked (`PAIRING_NS`), and with one computer. A new pairing needs the old one forgotten.
- A computer it is not paired with is disconnected, and what is typed goes only over an encrypted connection to the paired one.
- The chip is on only while the page shows and the device is awake.

The pairing's keys lie in `.r1metal/keyboard/bond`, the layout in `.r1metal/keyboard/layout`. After `Forget the computer`, `Rabbit R1` has to be removed in the computer's Bluetooth settings too before it pairs again.

## The way to the computer

1. `open_bluetooth` opens `/dev/stpbt`, which powers the chip's Bluetooth; the radio's setup is shared, as WiFi and Bluetooth are one chip ([WiFi](../hardware/wifi.md)).
2. The thread hands every packet between that node and `/dev/vhci`, by which the kernel's own Bluetooth takes the chip for a controller.
3. Over the kernel's management socket it sets the name, the kept keys and what computers see (`hw::bluetooth::mgmt`).
4. The computer connects over Bluetooth Low Energy and reads the services: a keyboard, its battery and its name (`hw::bluetooth::att`). Each stroke is a report of the keys that are down (`hw::bluetooth::keys`).

`Session` decides all of it without a clock or a file of its own: the thread tells it what came in and does the `Step` it answers. On the way off it stops showing itself first, so that the computer does not come back in the meantime.

## Proof

A simulation ran the real thread against BlueZ's emulated controllers: a second Linux with BlueZ found the device, paired, received the typed text with every character right, came back by itself after the keyboard was off and on, and was forgotten. It covers neither the R1's chip nor a Mac: whether the chip starts beside WiFi and whether macOS pairs is not proven yet.
