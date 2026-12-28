# Mnemo

Mnemo is the notes agent built into Memora. You connect your own AI key, ask in plain
words, and Mnemo finds, reads, writes, tags, links, moves and tidies your notes with
Memora's own tools. Every step it takes shows in the chat and in Activity, and every
change can be undone from History. Mnemo has no web access, no shell, and cannot delete
anything for good, empty the Trash, delete folders, import or export, read keys or change
settings.

Open it from the sidebar (on phones, from **More** in the bottom bar), with
<kbd>Ctrl</kbd>/<kbd>Cmd</kbd> + <kbd>J</kbd>, from the floating button (hide or show it
from the menu under your name), or with **Ask** on a note (**Ask Mnemo** on a folder). The console has it too
(`memora-cli`, then `/mnemo`).

## Set up

1. Open **Settings → Mnemo** and add a provider: OpenAI, Anthropic, or any
   OpenAI-compatible server (OpenRouter, a local Ollama or LM Studio, a router of your
   own). The key is sealed on your server and never sent back to the browser.
2. Its models are listed as soon as it is connected; **Refresh models** reads the list
   again (in Settings on each provider, or under the model picker in a chat). Or use
   **Add model** in the Models header to add one by its id. Pin
   the ones you use and pick a **default model**. In a chat, every model in the picker
   has a pin: the default's is filled, carries a **Default** badge and is listed first;
   tap another model's pin to make it the default for new chats.
   A server whose certificate you made yourself has to be trusted once: press **Trust it** in the provider's form, or
   see **Settings → Certificates** ([DEPLOYMENT.md](DEPLOYMENT.md#certificates-of-your-own)).
3. Optionally line up **fallback models** (their own card, **Add** in its header): when
   a reply's model fails after its retries, the next one carries on and the chat says so.

Models that can think get a **Think** button under the message box, beside Agents and
the context meter (Auto, Off, Low, Medium, High). It is one setting for every chat and can
be set before the first message. The levels follow what the model's family supports:
OpenAI reasoning models and Gemini Pro have no Off, Grok 3 mini takes Low or High, and
models that always think (DeepSeek R1, QwQ and the like) offer Auto only; a level a model
lacks becomes the nearest one it has. Claude and models Memora does not recognise keep
every level.

### Models for each job

Besides the chat model you can set, in **Settings → Mnemo → Models for each job**:

- a model that **reads images**: it looks at vault pictures (`describe_image`), and
  describes the pictures in your newest message when the chat model cannot see them
  (quietly; a short toast says so, or that a picture could not be read);
- a model that **makes images** (`generate_image`), shown in the chat and kept in a note on
  request;
- a model that **reads replies aloud** (Listen under a reply), with a voice;
- a model that **listens** (the mic in the message box).

The mic and Listen show only once their model is set. Without a model that makes images,
a chat model that can make them itself does it: OpenAI's chat models from GPT-5.4 on through
their own image tool, and any model whose provider says, or you say, that it makes pictures.

### Limits and abilities of a model

The sliders beside a model in **Settings → Mnemo → Models** set its context limit, its reply
limit, and whether it reads pictures, uses tools, thinks or makes pictures. Empty limits and
**Automatic** follow the best source there is, in this order: what the provider reports, the
same model at another provider, what its maker documents, your default for unknown models, and
then a guess of 32k. The list says which one it was. When a provider refuses a request as too
long, the limit it names is remembered too.

A setting belongs to one model id at one provider. The same id at another provider keeps its
own, because a router may offer it with a smaller window or without pictures. It stays when you
refresh the models, also when the model leaves the list for a while, and goes with the provider
when you delete that. A renamed model is a new model.

A context limit below the real one keeps long chats cheaper: they are folded into a summary
earlier.

## Chatting

- **Scope.** A chat is about your whole vault, or about one note or folder (Ask Mnemo on
  it). The **+** button attaches a picture from your device, notes, a folder or the whole
  vault.
- **While it works.** A line at the top of the message box says what Mnemo is doing and for
  how long. **Plan** (3/12), **Agents** (1/3) and **Queue** (2) in it each open their own
  list, a few rows first, then all of it, and close it again; the thick handle in the middle
  of the line opens or closes them all. Memora remembers how you left them. Send a new
  message to queue it, **Send now** to cut the reply and answer the new one, or **Stop**
  (the next queued message then goes out). A queued message can be edited in its row: it
  waits until you save, also when its turn comes. Thinking for too long?
  **Answer now** ends the thinking and has it answer from what it has, what it thought so
  far kept; in the console that is Ctrl+\ (Ctrl+Break on Windows). A reply keeps running if
  you close the tab or the server restarts, and the chat follows live on every device.
- **Reply to a message.** The arrow under a message, Mnemo's or your own, puts it above the
  message box: your next message answers that one. Select a few words first to answer only
  those. Mnemo does the same when your question is about something said earlier ("what did I
  ask first?"). Press a quote to go to the message it is from. In the console: `/reply`.
- **Long chats.** Only the latest questions go on the page at first; earlier ones come in
  as you scroll up (or with **Show earlier questions**), jump to them on the timeline, or
  open a search hit there.
- **Edit and regenerate.** Edit a message you sent, or regenerate a reply, and the
  earlier try is kept as a version. A ‹ 1/2 › switcher beside it flips between versions,
  on every device; the model only sees the version on screen. When you answer one of
  Mnemo's questions, your message quotes the question it replies to.
- **Boards in the chat.** A Kanban board you mention, Mnemo links or hands over, or a
  kanban tool works on shows under the reply as a board preview: how many cards are done,
  its lanes and their first cards, kept up to date while Mnemo and other agents change the
  board. Lanes fold open and closed, the whole preview folds, and **Open board** opens
  the board itself. In replies a board looks
  different from a note: a board icon and a violet accent. Ask for several boards in one
  note and Mnemo makes a board note per board and embeds each (`![[Board]]`).
- **Boards, all of it.** Mnemo can do on a board everything you can: create, turn a note
  into a board, rename, move, duplicate, colour and delete boards; add, rename, reorder,
  colour, limit, archive and delete lanes; add, edit, move, tick, archive, colour and
  delete cards with linked notes, due dates, tags and checklists; and put boards into
  notes. Four switches in **What Mnemo can use** (Boards: read, cards and lanes, create
  and manage, in notes) decide which of that it may do, and the mode you picked (see below)
  applies as for notes. Ask "what is overdue across my boards?" and Mnemo lists those
  cards (`kanban_due`) with their boards, and can tick them off or move them for you.
- **@mnemo in a note.** Write `@mnemo: <request>` in a note and Mnemo does it, with the
  note as context.
- **Skills.** Reusable instructions kept as notes in the folder `Skills` (one note per
  skill). Type `/` in the message box to run one.
- **Fleeting chats.** A chat that is not kept: it disappears, with its pictures, when you
  leave it, and stays out of the chat list, search and Mnemo's memory of you. Every tool
  and sub-agent still works; changes to notes are kept. Start one with the incognito icon
  on a new chat, or go to `/mnemo#fleeting-chat`.
- **The chat list.** Pin, rename, archive, export as Markdown or save as a note, and
  search everything said. **All chats** (`/mnemo/chats`) shows them on one page.
  **Filter** narrows either list to plain chats, or the ones about notes, boards or folders, one
  or several.
- **Activity.** `/mnemo/activity` shows what Mnemo did and for whom, with the timeline in a
  tab of its own.
- **Appearance** (the palette among the icons on the left; on phones under **More**). Theme, backdrop, text size and chat width (Compact, Wide, Full), kept
  per device. The width follows the room the chat has, so it holds when the side panes
  change.
- **Resizable panes.** On a desktop, drag the edge of the sidebar or of the side panel
  (Agents, In this chat) to change its width, like the page preview. Each keeps a
  minimum, a double-click resets it, and the width is
  remembered on the device.

## What it may do without asking

Pick a mode with the chip in the message box, or in Settings, Mnemo, Behaviour. It counts for
every chat.

| Mode | Notes | Sub-agents |
|---|---|---|
| **Read only** | Never change | Ask |
| **Ask first** (the start) | Every change asks | Ask |
| **Ask for big changes** | New notes and small edits go ahead; deleting, moving, renaming, merging and rewriting ask | Ask |
| **Never ask** | Change without asking | Ask |
| **Full auto** | Change without asking | Up to three run without asking |

When Mnemo asks, it does so with options to tap, plus **Other**; for sub-agents it says who
would run, on which model, and roughly how many tokens they will use. In the console the modes
are `/read`, `/ask`, `/big`, `/free` and `/auto`.

## Mnemo's plan

For a longer task (an audit of many notes, a reorganisation, a long edit) Mnemo first
lists its steps. They show as a checklist under **Plan** on top of the message box, each one
not started, in progress or done, updated live on every device; closed, the button still says
how many are done. Mnemo adds, edits, checks and removes single steps as it works.

The plan belongs to the chat, not to one reply: **Stop** leaves it as it was, and Mnemo
sees it again on your next message and carries on, changes it or clears it. It closes the
moment every step is done, and **Clear the plan** puts away a plan you no longer want (while
no reply runs). Without a plan, the checklist follows the reply's sub-agents.

## Schedules

**Schedules**, in Mnemo's sidebar (`/mnemo/schedules`; on phones under **More**), runs a saved prompt by itself: every day, on some weekdays or once a
month, at a time in your time zone (it stays at that time through summer time), in that of another city or at a
fixed offset such as UTC+7. What it did is a log on
the schedule's own page, newest first and apart from your chats, in the same bubbles: the steps, the notes it
read and changed, and what Mnemo wrote. It goes one way: nothing can be written in it. A line
marks each day, and *Period* shows the runs from one day to another. While one is going on, by its time or by
*Run now* under its prompt, the answer runs right below the prompt: what Mnemo does and writes, as it happens. *Stop*
takes the place of *Run now* meanwhile. Each run
also opens the notes, folders and pages it used, and where its tokens went. The page also has
*Edit*, what it does and when it runs next.

- **What it may do.** *Can only read* is the default: it looks up, sums up and answers. *Asks first* puts
  every change to notes, boards, tags or folders in the queue you approve from. *Can read and change* saves
  without asking; something Mnemo reads could mislead it, so keep that for jobs you trust. Read only mode in
  the chat holds for schedules too.
- **Model.** Each schedule can have its own. *Default model* is your default, else the first one you pinned; with
  neither, you choose one. A run never takes another model because its own is gone: it fails and says why.
- **Tokens.** A run uses them whether you look or not. It stops at the limit you set (200k by
  default, or as many as the model holds). Token use counts it like any chat.
- **Earlier runs.** Every run starts afresh, so its past costs nothing. Mnemo is told when it last ran and can look
  an earlier run up when the job compares with or builds on it: first the list, then the one it needs. You can
  also ask about a schedule's runs in a chat.
- A run has no sub-agents, makes no pictures, asks nothing and learns nothing about you. Type `/` in the prompt
  to use a skill, anywhere in it; in a chat it works the same.
- **History**, a tab beside the list, has the runs of all schedules by day, for one schedule or a period. *See
  results* on a schedule opens its log.
- A run the server missed is made up within 12 hours. Three failed runs in a row switch the schedule off,
  and its page says why.
- The last 30 runs are kept. Deleting a schedule deletes its log.

## Sub-agents

Mnemo can hand a task to a sub-agent: another model run that works on it alone and answers
Mnemo. Each one costs a conversation of tokens, so Mnemo does the work itself unless you ask
for sub-agents or a job is far too large for one chat, and starts three at most for a message
that does not mention them.

- A sub-agent runs on the chat's own model. **Settings, Mnemo, Jobs, Sub-agents** holds the
  order: the next model takes over only when the one before does not answer. Ask for a
  specific model in the chat by its full id or its short name; Mnemo uses exactly that
  model or tells you it is not there.
- When no model in that order answers, the sub-agent stops, fails and spends nothing more, and
  Mnemo goes on without it. It waits in **Needs you** (and at the top of the Agents panel):
  pick a model and it goes on from where it stopped, or leave it failed.
- The reply shows one line ("3 sub-agents · 2 working · 1 done"). **Agents**, at the top
  right of the chat, opens the Agents panel: every sub-agent, newest first, running, idle
  (it answered, and the plan has steps left) or done. Each card shows the sub-agent's id,
  model, tokens and context, and three sections, closed until you open them: **Instruction**
  (its task and Mnemo's instructions), **Activity** (its steps, live while it works) and
  **Answer**. Switch a sub-agent's model there.
- Mnemo manages its sub-agents: it can set one up ahead of its task, change its
  instructions, model or name, send a running one a message, wait for it, stop it, mark it
  done or remove it from the list, one at a time or all at once. Every sub-agent has a
  short id that never changes (a1, a2, …), so it can be renamed freely; ask Mnemo by id
  or by name ("mark a3 done", "stop all sub-agents").
- A sub-agent can also work in the background while Mnemo goes on; the reply does not end
  before every one has answered.
- A sub-agent can ask Mnemo a question, takes follow-ups, and summarises its own work when
  its context fills up. It cannot see your chat or ask you anything, so what the mode asks
  for it leaves to Mnemo.

## What Mnemo knows about you

Mnemo keeps short notes about you as it goes: how you like answers, who you are, what you
like. They are one plain list in **Settings → Mnemo → What Mnemo knows about you**: edit or
delete any of them, add several at once (one per line), or turn learning off. **Describe
me from my notes** lets Mnemo read your vault in a new chat and keep what it learns. A new
chat offers the same once, as **Tell Mnemo about you**, which you can skip. Nothing is
learned in a fleeting chat.

## Tokens

The ring in the message box shows how full the model's memory is for this chat. Tap it for the
parts (instructions, tools, your messages and attachments, answers, tool results, pictures),
what is kept free for the reply, where the chat will be folded into a summary, and what the
chat has sent, read from the provider's cache and written so far.

The line under a reply names both numbers: `Context 32k of 1M` is what the chat held after it,
`Used 555k` what the reply took. The second is the larger one because every request sends the
whole chat again, and a reply that opens notes and tools takes several: `24 requests`. Press the
line for what was sent and written. The console ends a reply with the same numbers.

Sizes are estimated before a request and corrected with what the provider counts, per model, so
the figures are right from the second message on. **Settings → Mnemo → Token use** adds up every
request by day, model and job (answers, sub-agents, summaries, titles, pictures), chats you
deleted included.

What keeps a chat small:

- **Tools open when needed.** Mnemo sees its most used tools and opens the others by group
  (boards, tags, history, sub-agents and so on) when a job needs them. The tools it is told
  about never change during a chat, so the provider's prompt cache keeps working. Switch it off
  under **What Mnemo can use** if a model has trouble with it.
- **Summaries.** Near the limit, the older messages are folded into a summary by the chat's
  model. In a very long reply the oldest tool results make room first. **Compact at** in the
  ring's panel (`/memory 50` in the console) picks the point for every chat: **Auto** waits until
  the memory is nearly full; 75%, 50% or 25% of the model's memory folds earlier, which keeps
  each request smaller. The ring then fills up to that point.
- **The provider's cache.** Claude requests ask for it; OpenAI and most others use it by
  themselves.

## What Mnemo can use and see

- **Tools per agent.** **Settings → Mnemo → What Mnemo can use** lists every tool: the
  Memora ones (reads and changes) and Mnemo's own (pictures, chats, plans, sub-agents).
  Tap a tool to switch it off or on, for Mnemo itself or for its sub-agents. A tool
  switched off on the Tools page does not exist for either.
- **Private from Mnemo.** Mnemo is listed with the agents in every note's, folder's and
  picture's privacy panel. Hide anything from it there: its searches, reads and picture
  tools then never see it, and neither do its sub-agents.
- **New changes from outside Memora.** Mnemo sees the same list as the sidebar
  (`list_outside`): notes and folders that appeared, were deleted, moved or renamed in
  the vault folder by hand or by another app. A new chat mentions how many are waiting,
  and **Ask Mnemo to sort these out** under the sidebar list opens a chat with the request
  typed in: Mnemo says its plan first, files, tags and links the notes, then marks what it
  handled as seen (`mark_seen` only clears the list). Hidden paths stay hidden from it.

## Storage and pictures

Notes, images and chats each warn at 90% and 99% of their room, in the app and in the
results tools return to agents. **Settings → Storage** shows how full each one is and sets
their limits; **Settings → Images** shows every image and the note that uses it.

## Languages

The whole interface comes in many languages: pick one in **Settings → Appearance →
Language** (per device; Auto follows the browser), and set the language new devices start
in, with the server's name, in **Settings → Server details** or during setup. Mnemo writes its
suggestions in the language you write to it.

## Reference

The HTTP routes, preferences and stream events are in the [API reference](API.md#mnemo-built-in-agent).
