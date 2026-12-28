# Werkbank

The lines, words and holds below are those of the old interface; [Touch](touch.md) tells how proposals and chats show there.

werkbank on the R1: its projects, the proposals that wait for the owner, the threads they talk to Claude in, and the open tickets. Code: `r1_funcore::domain::desk`, `r1_funcore::ui::screen::desk`, `crates/impshell/src/desk`. The device speaks to one door of werkbank's (`POST /r1`), whose calls and rights werkbank's own decision record tells (its ADR 0052).

## Pairing

`WERKBANK` begins with the lines that take what the device keeps; once it is paired they stand after the projects:

| Line | Click |
|---|---|
| `SCAN QR CODE` | the window that scans takes werkbank's code, shown on its page `SETTINGS > R1`, good once and for five minutes (`Pairing::parse`) |
| `FORGET` | it goes from the device on a second click; the owner also revokes the device on werkbank's page |

The code holds the door's address, under TLS alone, and a code the device trades for a token of its own (`POST /r1/pair`). Any other code says `NO PAIRING CODE`; one that is used or too old, `CODE REFUSED`. The token is kept in the safe ([Storage](../firmware/storage.md)), and no log tells it, nor a PIN. Where werkbank knows the device no more, the bar says `PAIR IT AGAIN`.

## Lists and pages

A click on a project opens what stands in it: the proposals to review, the threads, then the open tickets, whose click opens their proposal. Going back leads from there to the projects. The chosen line stays on what it stood on as lines come and go around it.

The device asks for what shows, and for nothing else (`State::want`): a thread every 4 s, a list every 20 s, a proposal once as it opens, and after a look that failed in 30 s. With the screen dark or another screen open nothing is asked, and no alarm wakes the device for werkbank.

## Talking to a thread

A hold on a thread's page records, and what was said goes to that thread as the button is let go, whatever shows by then. A click raises the keys instead. A message that did not reach werkbank stays on the page as `You, not sent`; nothing is sent twice by itself.

With a thread's messages werkbank tells how far Claude is, as `"claude":{"read":SEQ,"working":BOOL}`: the owner's newest message Claude has read, and whether it works on an answer (`Progress`). A werkbank that does not tell it leaves the owner's messages at `Sent`.

Gemini writes the recording down as it does everywhere on the device ([Services](services.md#gemini)), with the owner's key; without one the bar says `NO GEMINI KEY`. It is booked with the conversation on the cost screen.

## Approving

A proposal is approved by a hold on its page of more than a second (`HOLD_TO_APPROVE_NS`), then the PIN of six digits, never by voice. The approval names the revision that was read, so one written meanwhile is not approved unread. werkbank checks the PIN, counts the wrong ones and locks approving after five; its words stand at the top of the page. A proposal that touches who may reach what, or a secret, is approved on werkbank's own page alone, and the page says so.
