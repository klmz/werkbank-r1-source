# House

The lines and words below are those of the old interface; [Touch](touch.md) tells how the cards show there.

Home Assistant's cards on the R1: what an automation there puts on the device, and the answers the owner gives it. The device speaks the contract of the Miniem integration (`Mechanomythia/miniem-ha`), so a card shown to every device shows here too. Code: `r1_funcore::domain::house`, `r1_funcore::ui::screen::house`, `crates/impshell/src/house.rs`.

## The connection

The connection is an address, under TLS alone, and a long-lived access token. `HOUSE` asks for them while either is missing:

| Line | Click |
|---|---|
| `SCAN QR CODE` | the window that scans takes the token, the address, or both with a blank or a line's end between (`Piece::parse`). The Miniem integration shows both as one code: *Settings*, *Devices & services*, *Miniem*, *Configure*; Home Assistant itself shows a token's as it makes one |
| `ADDRESS` | the keyboard, for the address, over as many lines as stand above the keys (`Ui::house_text_length`) |

A code that is neither says `NO ADDRESS, NO TOKEN`. An address that differs from the one kept lets the kept token go, so that no server is sent a token meant for another (`Access::with`). Both are kept in the safe ([Storage](../firmware/storage.md)), and no log tells either. `FORGET`, the last line once the connection is whole, takes both away on a second click; the token stays valid in Home Assistant until it is deleted there.

## Looks

The device asks; nothing on it listens, and no port is open. The `house` thread asks `GET /api/miniem/cards` (`State::next`):

| When | How often |
|---|---|
| the cards show | every 5 s, with the state of each entity they name |
| the device is awake | every 20 s, over one connection kept open |
| the device sleeps | every 15 min, woken by the clock's alarm ([Sleep](../firmware/sleep.md#the-alarms-list)) |
| the last look failed | after 60 s, awake |

The first look after a start, and the first after a failure, makes the device known there as `Rabbit R1` (`POST /api/miniem/register`), without a push token. A card newer than any seen since the start plays the notice, asleep too; the cards of the first look are no news.

## Cards

Each card's lines stand one under another, rows and columns taken apart:

| Card's part | Line | Click |
|---|---|---|
| title, subtitle | the title over the subtitle | `CLICK TO TAKE IT AWAY`, then the card is dismissed |
| `text` | the text | swings |
| `button` | the label | goes back with the values of all the card's inputs; one that opens an address only tells that a phone does |
| `text_field` | the label over the value | the keyboard |
| `switch`, `select`, `slider` | the label over the value | the other value, the next option, a step further and from the end back to the start |
| `entity` | its name over its state | swings |
| `image` | `PICTURE` | swings |

The chosen line stays on the button it stands on as cards come and go around it (`Panel::anchor`); where its card is gone it goes to the first title. An unchanged card keeps what was set on its inputs.

Why a look or a press came to nothing shows in the bar: `NO NETWORK`, `NO ANSWER`, `TOKEN REFUSED`, or `NO MINIEM THERE` where the integration does not answer. A press is sent once over a connection of its own and never again by itself.
