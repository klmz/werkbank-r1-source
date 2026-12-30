# Touch

The interface the device opens with: for the finger, the wheel and the button only helping. It shows four things: Home Assistant's dashboard, werkbank's proposals, werkbank's chats and the computer it types on, with Home Assistant's cards over any of them. Code: `r1_funcore::ui::touch`; what it shows and asks is that of [Remote](remote.md), [Werkbank](werkbank.md), [Keyboard](keyboard.md) and [House](house.md).

The other interface, which [Interface](interface.md) and the [Style guide](style-guide.md) describe, holds the rest: the robot, calls, Signal, notes, the camera, news. `The old interface`, under `Sound, clock and power`, opens it on a second tap, and `OLD INTERFACE` in its `SETTINGS` leads back (`Ui::is_touch`). While it is hidden Signal neither connects nor wakes the device. The passphrase's window and a ringing alarm look the same in both.

## Moving about

There are no tabs, titles or back buttons: all of the screen is content, and a finger moves it.

| Finger | Does |
|---|---|
| sideways | the next of the four columns, Home, Proposals, Chats and Computer; of two, Home and Computer, where werkbank's are hidden |
| to the right on an opened page | back; the page under it shows as it goes |
| to the left on a proposal | the PIN's keys |
| up and down | scrolls |
| down from the top edge | pulls down the clock, the battery and the settings; up puts them back |
| up from the bottom edge | turns the screen off |

A page follows the finger and goes on where it was moved 150 px or flicked, else back (`TURN_TRAVEL`, `FLICK_TRAVEL`). The way is chosen after 12 px (`SLOP`) and kept until the finger lifts. What cannot be undone takes a second tap within five seconds and says so on its line (`ARMED_NS`).

The wheel scrolls. A press of the button turns the screen off, which leaves a computer connected for a while ([Keyboard](keyboard.md#with-the-screen-off)); held, it talks on Home, where a chat is open or a computer is paired on its page, and leads to Chats from anywhere else.

## Without werkbank

`Werkbank pages`, under `Sound, clock and power`, hides Proposals and Chats (`Settings::has_desk_pages`): Computer then stands next to Home, werkbank is asked nothing (`Ui::desk_place`), the device starts on Home, and the button held where nobody listens leads there. The pairing and the chosen start page are kept for when they show again.

## Home

The dashboard's main views stand one under another (`Panel::rooms`), each tile a row; a view only a tile opens is a page of its own. A tap does what the tile does in Home Assistant. A finger that rests 240 ms on a row with a value and is then drawn sideways sets it (`HOLD_NS`), the row filling as far as the value goes; a quicker one changes column.

A finger held on the line at the foot, or anywhere no tile stands, or the side button held, records what Home Assistant is to do (`Ui::does_house_hear`); sliding up throws it away, as in a chat. The foot then shows what was understood, and for ten seconds what Home Assistant's assistant answered ([Remote](remote.md#what-is-said)). The device may be put to sleep at once: it stays connected until the answer is there.

## Proposals and chats

Both lists span all projects (`Place::Everything`): the device asks for the projects every 20 s, then for what stands in one project after another where it was not read yet, where the count of waiting proposals changed, and where the last reading is 300 s old, those with a proposal waiting first (`Round`). A project werkbank refuses to tell of is passed by.

A proposal is approved by a tap on `Approve` or a swipe to the left, then the PIN; the list comes back once werkbank took it.

What the owner said in a chat stands at the right on a ground of its own colour, what they are told at the left under the name of who says it. Under each message of the owner's since the last answer stands how far it came: `Sending…`, `Sent` once werkbank has it, `Read by Claude`, or `Not sent`. While Claude works on an answer three dots go round under the last message (`Book::is_claude_working`).

In a chat a finger held anywhere, or the button, records; letting go sends, and sliding up 120 px before that throws it away. A tap on the line at the foot raises the keys. There is no muting here. Without a Gemini key the foot says so, and the hold opens the scanner for it.

## Cards

The device looks for cards every 5 s while awake and every 15 minutes asleep. A card of Home Assistant's rises over whatever shows, also over what is being typed, and wakes the device (`Ui::take_card_wake`). It takes no touch in its first moment, so that a tap meant for what was under it does nothing. Drawn down it waits for later: it comes back when it changes, when the device wakes, or from `Cards for later` in the settings. `Dismiss` takes it away in Home Assistant too. Several come one after another.

## Keys

`Pairing and keys` has a line for each key: `Set`, `Missing`, `Refused and removed` or, until the safe was read, `Looking…` (`Ui::has_key`, `Ui::is_key_refused`). One button scans either, as a key tells its service by its form. Talking needs Gemini's; Claude's only serves the robot of the other interface.
