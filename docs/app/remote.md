# Remote

The lines, words and wheel below are those of the old interface; [Touch](touch.md) tells how Home shows the same dashboard.

A dashboard made in Home Assistant, shown on the R1 as tiles that switch, open and turn what they stand for. The owner builds it with Home Assistant's own editor; the device draws it its own way. Code: `r1_funcore::domain::remote`, `r1_funcore::ui::screen::remote`, `crates/impshell/src/remote.rs`. The connection is the one of `HOUSE` ([House](house.md#the-connection)); without it `REMOTE` has one line, `SET UP HOME ASSISTANT`, which opens `HOUSE`.

## Which dashboard

Where the owner chose none, the first dashboard whose path or title is `r1`, or begins with `r1-` or `r1 `, or holds `rabbit`, is shown (`Board::is_for_device`); where there is none the screen lists all there are, the one Home Assistant opens on among them, under `CHOOSE A DASHBOARD`. The last line, `DASHBOARD`, opens that list again. A choice is kept in `.r1metal/house/dashboard` ([Storage](../firmware/storage.md)).

## The conversation

While `REMOTE` shows and the device is awake, the `remote` thread has a WebSocket open at `/api/websocket`; it asks for the dashboards, for the chosen one's config and for the states of the entities that config names, and is told each change (`Talk`). A dashboard changed in the editor is read anew at once. The socket closes as the screen is left or the device sleeps, so the remote costs nothing elsewhere. A conversation that fails is begun again after 2, 5, 15 and then every 60 seconds, after a refused token after 10 minutes; one silent for 25 s is asked whether it is there, and given up at 40 s.

What was last told stands while the next conversation begins. A click on a tile meanwhile waits for it, 10 s at the most, as what the click does hangs on the state. The bar says `CONNECTING`, why a conversation failed in the words of `HOUSE`, or `NOT DONE` where Home Assistant refused what a click asked.

## What is said

Home of the [Touch](touch.md) interface takes commands said. Gemini writes the words down (`Subject::House`), and one message, `assist_pipeline/run` from `intent` to `intent`, hands them to Home Assistant's own assistant (`Order::Say`), which knows the house and does it. The device itself knows no command. What the assistant may touch is what Home Assistant exposes to it.

The pipeline is the first whose name says it is made for the device, by the same rule as a dashboard's, `R1` for one; without one it is the one Home Assistant prefers. One with a language model as its conversation agent understands free speech in any language; Home Assistant's built-in agent knows fixed sentences in one.

Commands go one after another, each in the same talk as the one before, so that "and the other one" is understood while the connection lasts. Each is given 30 s (`RUN_S`) and gets one answer: the assistant's words, or that Home Assistant was not reached. One that could not be sent is not sent later.

## What shows

`Plan::read` takes every card apart, sections, stacks, grids and conditional cards too, and makes a tile of each that names an entity or has a tap action: tile, button, entity, light, thermostat, entities and most custom cards. Headings and cards' titles stand over the tiles that follow. Left out are cards without either, such as text, maps, graphs and pictures, names that are templates, and all past 300 tiles. `visibility` and conditional cards are followed for conditions on states and numbers; one the device cannot tell shows its tile.

A tile shows an icon, its name and its entity's state; one at work is lit, with a line as long as its value goes. The icon is the drawing nearest the one set in Home Assistant, else its kind's (`screen::remote::icons`). In a theme without rows of tiles they are plain lines.

Under a view's tiles stand the other views, but subviews, which only a tile opens. Back goes to the first view, then to the menu. While Home Assistant's cards wait, a line that opens `HOUSE` stands on top.

## What a click does

The card's own tap action counts: `perform-action`, `navigate` within the dashboard, `more-info`, which turns the value, and `none`. A link to a page does nothing. Without one the entity's kind decides (`to_press`): lights, switches and fans switch, covers open, close or stop, scenes and scripts run, media plays or pauses, locks lock and unlock. Unlocking, opening a garage door, a door or a gate, and what the card asks a confirmation for take a second click, `CLICK AGAIN TO CONFIRM`.

## Turning a value

The button held on a tile with a value, or a finger resting on it, gives the wheel to that value (`Dial`): brightness, a cover's position, a fan's speed, a target temperature or humidity, the volume, a number, an option of a list. A finger drawn up or down turns it too. The value goes to Home Assistant as it is turned, every 300 ms at the most. A click ends it, or six seconds without a turn. A click on a thermostat, a number or a list begins it as well, as these have nothing to switch. On any other tile a hold talks to the robot.

## The start screen

`START SCREEN` under `SETTINGS` makes `REMOTE` the screen the device starts and wakes on ([Interface](interface.md)).
