# Services

Two paid services, each called with the owner's own key: **Claude** (Anthropic) does all thinking and writing, **Gemini** (Google) listens, reads aloud, interprets and draws. `r1_funcore::ai` builds requests and parses responses, one file per use. `crates/impshell/src/ai/` sends them:

| File | Does |
|---|---|
| `mod.rs` | `Account`: keys, ledger (below) |
| `request.rs` | requests over the connections a stay leaves open, whole or streamed |
| `chat.rs` | the conversation's turns, and `ask_claude`, by which every request to Claude goes |
| `write.rs` | what Claude writes beside the conversation: summaries, recollections, rundowns, Signal's auto mode, the browser's steps, the reading of a request to the bell and of one for the rundowns |
| `transcript.rs` | the one `transcribe` every recording is written down by, each named in the log and booked as its `transcript::Subject` says; its connection made ahead (`prepare`) |
| `aloud.rs` | a reader's passages, each asked for on a thread of its own |
| `live.rs`, `session.rs` | translator sessions over a WebSocket |
| `image.rs` | the image model: a photo redrawn for the pixel cam (`redraw`) and a picture drawn of words for the conversation (`draw`) |
| `keys.rs` | the `keys` thread, which checks and stores the keys |

## The keys

| Service | Begins with | File | Checked at |
|---|---|---|---|
| Claude | `sk-ant-` | `.r1metal/ai/claude` | `GET https://api.anthropic.com/v1/models` |
| Gemini | `AIza` or `AQ.` | `.r1metal/ai/gemini` | `GET https://generativelanguage.googleapis.com/v1beta/models` |

Which service a key is for is told by how it begins (`Service::of_key` in `r1_funcore::ai::key`); after that come letters, digits, `-`, `_` and `.` alone (`parse_key`). A key goes to its own service and to no other: the headers that carry it are made from it (`Service::to_headers`). The check costs nothing; `parse_verdict` reads the response:

| Response | Meaning | Key |
|---|---|---|
| 200 | works | accepted |
| 401 of type `authentication_error` (Claude), or a refusal with the reason `API_KEY_INVALID` (Gemini) | unknown to the service (mistyped, deleted, revoked) | rejected |
| other 401 or 403 with an error | known to the service, without leave to list the models | accepted |
| anything else, or no response | undecided | not stored |

| Source | Checked by | Stored |
|---|---|---|
| `r1 flash`, which asks for one after the other, unless the R1 already runs r1metal with both and the flash erases no user data ([r1metal](../../README.md#use)) | `r1`, before anything is written | in the boot image's `flashed` file ([Logs](../firmware/logs.md#the-logging-switch)); the device stores them on the first boot of that flash |
| `r1 key` | `r1` | sent over the console (`key KEY`, [Console](../firmware/console.md#verbs)) |
| a QR code of the key, as `r1 key --qr` shows one, scanned in the key window ([Interface](interface.md#the-api-keys)) | the device, over its network | if accepted |

A key stored replaces the one before it to the same service. While one is lacking the key window asks for it, Claude's first, or lets the owner go on without. What needs a lacking key says `NO CLAUDE KEY` or `NO GEMINI KEY`; everything else goes on.

**On the computer** (`crates/flasher/src/key/`): input is not echoed, Ctrl-C restores the terminal. At a terminal `r1` prompts again until a key is accepted or the line is empty; otherwise it reads the first line, and a rejected key is an error. The check uses its own TLS (`rustls` with `aws-lc-rs`, roots from `webpki-roots`), 10 s per connection attempt and per read or write, and reads at most 64 KiB. `r1` prints the key's length, never the key. `r1 key --qr` draws the key as a QR code, level M (`LEVEL`), every module two spaces in its colour as their background (`ACROSS_MODULE` in `terminal.rs`); the code and the scrollback contain the key in clear text.

**On the device** the `keys` thread stores a new flash's keys once the settings are read, then reports which are stored, a partition that cannot tell counting as none (`key::Report::with_start`). A console key is stored unchecked (`r1` checked it). The log records check status and storage, never a key.

**A key rejected later.** A refusal of an unknown key on any request or session makes the `keys` thread check the stored keys again. One that its service rejects then too is deleted (`Verdict::should_remove`), and the key window opens over home with `KEY REFUSED`. No other error deletes a key.

## Account

`Account` is the only path to the services: no code outside `crates/impshell/src/ai/` holds a key, a service's address, a connection, a response status or the ledger. Callers pass in their input and get back text, a picture, a session, or a `Fault` (`r1_funcore::ai::fault`): `NoKey` with the service, `Limit` ([Spending limit](#spending-limit)), `Offline`, `Refused` or `Temporary`. A refusal is `Refused`, except one of status 429 or 5xx (`is_temporary`), or one of Claude's that passes told inside an answer that had begun (`Refusal::is_passing`). Each subject's funcore state makes the `Fault` a `domain::cause::Cause`; the interface picks the word on screen (`cause_word` in `ui/words.rs`).

- **Holding.** `Account::hold`, `hold_quietly` and `keep_hold` read the key to the service they are told, then hold the network: without a key nothing is held.
- **Connections.** Connections opened during one stay remain in the account's pool until the stay ends ([Network](../firmware/network.md#http-and-websocket)). A request a server closed the pooled connection on before it was sent goes once more on a new one; a `POST` the server received is never resent, since it may have been processed and billed (`should_retry` in `r1_funcore::codec::http`).
- **Pre-connect.** While a job said records, the connection its words go over is opened as soon as its stay stands (`voiced::take_stay`, `transcript::prepare`), and the conversation opens the one to Claude as well (`Conversation::prepare`). Nothing is opened where no key is kept or the month's cost is at the limit.
- **Answers.** An answer is read up to 4 MiB (`ANSWER_BYTES` in `r1_funcore::ai::request`), and each event of one that streams is held to the same.
- **Ledger.** Only the files in this directory write the ledger (`Account::add`). A failed write is logged.

## Claude

Every request is a `POST https://api.anthropic.com/v1/messages` that streams (`models::chat::ADDRESS`), its body built in `r1_funcore::ai::chat::request`, its events put together by `Stream` in `r1_funcore::ai::chat::answer`. The network is held until the answer's end: the service keeps no work to come back for. An answer whose connection breaks before its end is none, and is booked as far as it was counted; one that broke after its end stands.

- **The conversation** (`turn_request`) carries the instructions, the whole thread and the tools. The thread's items are kept as Claude takes them, a message a line, and an answer goes back unchanged, its thoughts included. Messages of one role after another go as one, a call the power's end left without a result gets one (`INTERRUPTED`), and a thread the service folded begins with a message of the user's (`FOLDED`).
- **Cache.** Instructions and thread are kept in the prompt cache for an hour (`cache_control`, ttl `1h`): the robot is asked many times a day, minutes apart. Beside the conversation nothing is cached.
- **Folding.** From 150,000 tokens on (`COMPACT_THRESHOLD`) the service folds the thread (`compact_20260112`); the device then keeps the thread from the answer that holds the fold on.
- **Web search** is Claude's own (`web_search_20250305`), told roughly where the device is where the place service knows (`build_tools`). A long answer the service pauses (`pause_turn`) is sent back and goes on (`Answer::is_paused`).
- **Photos** go as JPEG images after the message's words.
- **Reasoning modules.** `with_modules` appends the 39 modules of SELF-DISCOVER (`crates/funcore/assets/ai/modules.txt`) to the instructions of summaries, rundowns, recollections, the browser's steps, the readings of requests and the conversation; not to auto mode's.
- **No thinking budget and no temperature** go with a request: the models take neither. How much they think is the effort.

### Language models

Each use has a model and an effort of its own (`Task`, `Terms::thinking`), set under `FEATURES` in the settings ([Interface](interface.md#settings)) and kept as `model USE MODEL EFFORT` ([Storage](../firmware/storage.md#layout)); each is `claude-sonnet-5-6` at `medium` on a new device (`Thinking::STANDARD`). A line that names another service's model reads as none.

| Use (`Task`) | Word | Set by |
|---|---|---|
| the conversation (`Chat`) | `robot` | `CHAT MODEL`, `CHAT REASONING` |
| recollections (`Recollect`) | `recollection` | `RECOLLECTION MODEL`, `RECOLLECTION REASONING` |
| the summaries of notes and translations (`Summary`) | `notes` | `SUMMARIZE MODEL`, `SUMMARIZE REASONING` |
| the day's rundowns (`News`) | `news` | `MODEL`, `REASONING` under the news' settings |
| auto mode's replies (`Auto`) | `auto` | `AUTO MODEL`, `AUTO REASONING` |
| the browser's steps (`Web`) | `web` | `MODEL`, `REASONING` under the web's settings |
| the reading of a request to the bell (`Bell`) | `bell` | `MODEL`, `REASONING` under the bell's settings |
| the reading of a request for the rundowns (`Rundowns`) | `rundowns` | `REQUEST MODEL`, `REQUEST REASONING` under the news' settings |

The models, the cheapest first: `claude-haiku-5-5`, `claude-sonnet-5-6`, `claude-opus-5-6`, `claude-fable-5-2`. The efforts: `low`, `medium`, `high`, `xhigh`, `max`; every model takes each.

## Gemini

| Use | Request | Model |
|---|---|---|
| Listening | `models/gemini-transcribe-1:generateContent`, the recording in base64 as `audio/m4a`, at most 14 MB (`transcript::MAX_BYTES`), with the words to spell as they are written (`customVocabulary`): the user's and the robot's names for the conversation, the owner's spellings for a message for Signal. It tells the language by itself. The answer comes whole | `gemini-transcribe-1` |
| Reading aloud | `models/gemini-3.8-flash-lite-tts:streamGenerateContent`, a passage a request, how it is said beside it as its `style`; the voice comes as samples at 24 kHz while it is made | `gemini-3.8-flash-lite-tts` |
| Interpreting | a WebSocket (`BidiGenerateContent`), samples at 24 kHz both ways, what is said both ways written down too | `gemini-live-1` |
| Pictures | `interactions`, a square JPEG of 1024 pixels a side, `store` false | `gemini-nano-banana-2.1` |

`VOICE` is `Sulafat` for each model that speaks.

- **A reader's session** (`ReadingSession`) keeps a connection for its passages. Each passage is read on a thread of its own, which hands on every event and the end as `aloud::News`; one the reading lets go of is read no further than its next event. A passage the service says nothing of for 10 s ends the reading (`STALL_TIMEOUT` in `r1_funcore::domain::aloud::reading`).
- **A translator's session** (`Interpreter`) begins with its setup and stands once the service says `setupComplete`; a service that closes before that is logged with its status. While the model's voice sounds the microphone sends silence, and the model is not cut short (`NO_INTERRUPTION`). The session ends as its socket closes, by the owner or by the service, which lets no connection stand for longer than it says (`goAway`, logged). A remark is over once the model's turn is (`turnComplete`, `Dialogue::end_reply`).

**Timeouts.** HTTP requests: 120 s per read (`TIMEOUT` in `r1_funcore::ai::models`). Translator: 15 s for the session to stand, then 3 s for each send (`SEND_TIMEOUT`).

**Logging.** A refusal logs the HTTP status, the error code and the message; for a 401, and for a key the service does not know, the message is left out, since it may show part of the key (`Refusal::to_log_line`).

## Prices

Prices are constants next to each request, taken from the services' price pages; when a price changes, its constant must change too.

| What | Price |
|---|---|
| `claude-haiku-5-5` | per million tokens $0.10 in, $0.01 read from the cache, $0.20 written into it for an hour, $0.50 out; above 100,000 tokens in $0.50, $0.05, $1 and $2.50 |
| `claude-sonnet-5-6` | $2, $0.10, $4, $10 |
| `claude-opus-5-6` | $4, $0.20, $8, $20 |
| `claude-fable-5-2` | $8, $0.20, $16, $40 |
| Claude's web search | $0.01 a search (`SEARCH_MICROS`) |
| `gemini-transcribe-1` | about $0.0032 a minute, by the recording's seconds |
| `gemini-3.8-flash-lite-tts` | $12 per million tokens of voice, 25 a second, as from January 2027 |
| `gemini-live-1` | per million tokens $0.75 text and $3 sound in, $4.50 text and $12 sound out, as the service counts each turn; at the least $0.005 a minute heard and $0.018 spoken |
| `gemini-nano-banana-2.1` | $30 per million tokens of picture, 1,120 for one of this size; what goes in is booked at $1 per million, which is more than it costs |

Costs use the service's own counts where it gives them. Claude's are priced at the rates of the model the answer names, and at the cheapest model's for a name not known (`Model::named`, `r1_funcore::ai::tokens`). An answer that failed or ended without text is booked as far as it was counted.

## Spending limit

`LIMIT`, a line of the cost screen ([Interface](interface.md#cost)), is the most the services may cost a month together: $1, $2, $5, $10, $20, $25, $50 or $100, or none; $25 on a new device (`LIMITS`, kept as `limit N` or `limit none`). Work paid for reads the ledger first and is not asked while the month's total by the clock on screen is at the limit (`Account::paying`, `Terms::check_limit`). It comes to `Fault::Limit`, which, as a missing key, stops such work until its screen opens again (`Fault::is_stalling`); the screens say `LIMIT REACHED`. A ledger that cannot be read holds the work back as a failure this time. A cost is known once its answer is read, so work under way as the limit is reached may take the month past it.

## Ledger

`.r1metal/ai/ledger` (`Ledger` in `r1_funcore::ai::ledger`) records every cost: a text file, one line per month, newest first.

```
2026-10 15 6390 15360 6585 663180 3 240 352380 18000 3 2100 2 70000 1 50000 2 30000 12 40000 5 50000 4 900 1 800 1 6000 1 5000 2 400 3 3000 2 4000 6 1500 1 900 4 1200 2 27000
```

| Fields | Content |
|---|---|
| 1 | month, local time |
| 2 to 5 | pictures; their text-in, image-in and image-out tokens |
| 6 | the month's total in millionths of a dollar, at the prices in force when each item was paid |
| 7, 8 | notes with a complete, stored transcript; seconds of their audio transcribed, failed notes included |
| 9, 10 | cost of pictures, cost of the notes' transcription |
| 11, 12 | summaries of notes, cost |
| 13, 14 | rundowns, their cost with that of the requests for the rundowns, read by the language model with its web searches and said |
| 15, 16 | translator sessions, cost |
| 17, 18 | readings aloud of the news, cost |
| 19, 20 | conversation turns, the conversation's cost |
| 21, 22 | the conversation's web searches, cost |
| 23, 24 | names said to the Pokédex, cost |
| 25, 26 | summaries of translated conversations, cost |
| 27, 28 | readings aloud of a note's summary, cost |
| 29, 30 | readings aloud of a translation's summary, cost |
| 31, 32 | messages said for Signal, cost |
| 33, 34 | replies of Signal's auto mode, cost |
| 35, 36 | readings aloud of what came on Signal, cost |
| 37, 38 | the language model's steps for the browser, their cost with that of their web searches and of the requests said |
| 39, 40 | readings aloud of the browser's page, cost |
| 41, 42 | requests to the bell the language model read, their cost with that of the requests said |
| 43, 44 | pictures the image model drew for the conversation, cost |

Each field pair is a kind of `Kind` in `Kind`'s order; the cost screen groups them by app ([Interface](interface.md#cost)). A cost is entered by the one `Ledger::add` as a `ledger::Entry` tells: one of a kind (`Entry::one`), or work beside what the kind counts, which adds its cost and counts none (`Entry::work`). When the phone unlinks the R1, Signal's kinds (fields 31 to 36, `ledger::SIGNAL`) are set to nought in every month and the ledger is kept; each month keeps its total, which then holds money no kind tells of (`Ledger::forget`, [Signal](signal.md#unlink)).

| Event | Adds |
|---|---|
| The image model's response is parsed, before the picture is saved; also a response without a picture that has token counts (`image::book_failed`); as its subject is booked (`image::Subject::book`): a photo redrawn (`Subject::Photo`, `Kind::Picture`, with its tokens in fields 3 to 5) or a picture drawn for the conversation (`Subject::Drawing`, `Kind::Drawing`) | one picture of its kind and its cost |
| A summary, a note's or a translation's (`Entry::summary`); a rundown of a day's edition (`Kind::Rundown`), so an edition adds one for each rundown made; a reply of Signal's auto mode (`Work::AutoReply`, `Kind::Auto`); a step of the language model's for the browser, a request it resolved or a page it wrote (`Work::Page`, `Kind::Web`); a request to the bell the language model read (`Work::BellCalls`, `Kind::Bell`); each also where it ended without text and has token counts or made a web search, as its answer ends (`Written::book`, `Ledger::add_failed_work`); a translator session with a nonzero cost (`Ledger::add_session`) | one, and its cost; a step of the browser's costs its tokens and a cent for each web search among its answer's items (`Written::new`), one that came to nothing too |
| A reading aloud that cost anything, however many passages, one let go of on its way as far as its voice came (`Reading::finish`), of its kind (`ReadingSource::ledger_kind`): the news, a note's summary, a translation's summary, what came on Signal, or the browser's page | one, and its cost |
| A note's audio sent for transcription (a note over 20 minutes goes in pieces; `Subject::Note`, `Ledger::add_sound`) | seconds and cost to notes, no count |
| A note's complete transcript is stored | one note, no cost |
| A turn's first response | one turn, and its cost |
| A turn's later responses, its transcription (`Subject::Conversation`), what is said to a thread of werkbank's (`Subject::Desk`), its voice, a recollection (`Entry::work(Kind::Chat)`, `Ledger::add_reading`) | cost to the conversation, no turn |
| A web search of a conversation's answer, a failed one's too (`Answer::add_to_ledger`, `Kind::Search`) | one, and its cost |
| A name said to the Pokédex is transcribed (`Subject::PokedexName`, `Kind::Pokedex`) | one, and its cost |
| A message said for Signal (`Subject::Message`), words for a computer (`Subject::Keyboard`) or a command for Home Assistant (`Subject::House`) are transcribed (`Kind::Dictation`) | one, and its cost |
| A request said to the browser is transcribed (`Subject::WebRequest`, `Entry::work(Kind::Web)`) | cost to the browser's steps, no count |
| A request said to the bell is transcribed (`Subject::BellRequest`, `Entry::work(Kind::Bell)`) | cost to the bell's requests, no count |
| A request for the rundowns is read by the language model (`Work::RundownLines`), at its tokens and a cent for each web search among its answer's items, one that came to nothing too; a request said for them is transcribed (`Subject::RundownsRequest`); both as `Entry::work(Kind::Rundown)` | cost to the rundowns, no count |

Parsing: a line is read from its month and its first 5 numbers (fields 2 to 6, `REQUIRED_FIELDS`); a later field that is not a number, or is missing, counts as 0, so a line that ends at field 42 reads with the drawn pictures' fields as 0, and words after field 44 are ignored. A line without a month or those 5 numbers is skipped, and so is a line of 6, 8, 17 or 22 words, month included, the lengths of the ledger's older forms (`OLD_FORM_WORDS`). Two lines for the same month are summed. `money::dollars` formats every amount for screens and log: rounded to the cent, `$0.00` for zero, `<$0.01` for a nonzero amount under half a cent. The cost screen shows the ledger ([Interface](interface.md#cost)).
