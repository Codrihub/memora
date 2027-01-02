# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- **Folder listing cache:** a walk reuses a folder's listing (`read_dir` names and kinds) when the folder's mtime and size are unchanged and older than a 2 second racy window, so an idle vault does one `stat` per folder instead of a `read_dir` per folder on every call; folders that changed — and any folder changed within the last 2 seconds, which the window covers — are listed again, so a change never goes unseen.

## [3.5.3] - 2026-12-29

A small round for chats with Mnemo: answer one exact message, choose how far it may go, keep the queue in order, and
sub-agents that run only when the work needs them.

### Added

- **Five modes for what Mnemo may do without asking**: Read only, Ask first, Ask for big changes (small edits go ahead,
  deleting, moving and rewriting ask), Never ask (only sub-agents still do) and Full auto, which was called Auto.
- **Reply to a message**, Mnemo's or your own, or to a few selected words of it. Mnemo quotes an earlier message too when
  your question is about it, and a press on a quote goes there.
- **Queued messages can be edited** where they are. One waits until you save, also when its turn comes.
- **An order of models for sub-agents** (Settings, Mnemo, Jobs). When none answers, the sub-agent stops, spends nothing
  more and waits in Needs you for a model; picked one, it goes on from where it stopped.
- **The update badge names the new version.** A press shows how to update the way your Memora was installed (npm, Docker,
  the Linux installer or source), with the commands ready to copy.
- `search_memory` takes a `pattern` for how notes are written, such as numbered lists, and counts them per folder.

### Changed

- **Sub-agents run on the chat's own model**, not on the default model and its fallbacks, and Mnemo starts them only for
  work that needs them: three at most, unless your message asks for more. One is done as soon as it answered, and idle
  only while the plan has steps left. Their instructions, activity and answer stay closed until you open them.
- **What Mnemo is at sits in the message box**, one line at its top: what it does, how far the plan is and how many
  messages wait. Plan, Agents and Queue open there on their own or all at once with the handle on the line, a
  few rows or all, and stay as you left them; queued messages are dragged into order. While you type a message for the
  queue, Stop stays beside Send.
- The line under a reply stays one line on every screen.
- Mnemo knows which message you replied to, speaks of its own messages as its own, and no longer ends with a list of
  answers you could send.
- The tool that starts sub-agents no longer lists every model, so a provider with hundreds of them no longer makes every
  request larger.

## [3.5.2] - 2026-12-29

A small round: folders keep the order you give them, you can ask what an agent did, and Mnemo asks again when a
model breaks off halfway. Thank you, @ast0ne1, for the ideas about sorting and the report on notes from outside!

### Added

- **Sort any folder, for good.** Notes and folders go by last change, creation, title, file name, folder or size,
  either way, in Structure, Folders, Notes and the sidebar. The order is kept on the server for the folder and the ones
  in it, so it is the same on every device, in the console and for every AI. Mnemo and connected agents can sort a
  folder too (`set_folder_meta`), and Activity shows who sorted what and how. No file is renamed.
- **Lists in parts, for agents**: `list_memory` and `list_folders` take a sort, a folder, a start and a limit, and say
  how many there are, so "the ten newest notes" is one short call. Without arguments they answer as before.
- **Ask about an agent.** "What did Codex do last?", "which notes did it make, oldest first?": Mnemo and connected agents
  can ask the activity log about one agent, for what was made, changed, deleted or moved, in either order and in parts
  (`get_logs`), and list the notes an agent made or changed last (`list_memory`). No new tools.
- **Compact at**: the ring in the chat has a choice for when older messages are folded into a summary: Auto, or 75%, 50%
  or 25% of the model's memory. `/memory 50` does it in the console.
- Long lists of notes come in pages that say which part is on screen.

### Changed

- The line under a reply of Mnemo names its numbers: `Context 32k of 1M · Used 555k · 24 requests`, where `555k in`
  read like the size of the chat. Press it for the details; the console shows the same.
- **The short tool list says what each tool takes**, for Mnemo and for agents that use it: `get_history(path*, limit)`
  where it only gave the name. AIs guess less and look up less. `get_todos` takes a folder too.
- `digest` names the notes touched by their path, the latest first.

### Fixed

- **A reply that ended in tags like `</｜DSML｜ invoke>`, or in nothing at all.** Some models, DeepSeek for one, at
  times write a tool call as text. Mnemo no longer shows it and asks the model again, twice at most; after that a
  fallback model takes over, or the chat says what happened. Sub-agents do the same.
- **Searching a list for a name written as one** (`sonnet-claude`) finds that name, not everything with both words in it,
  and what is called just that comes first. It counts for models, tools, tags and every other small list.
- **Tools take numbers sent as text** (`"25"`), as some clients send them, instead of refusing the call. A `patch_memory`
  whose text to replace is not in the note names that text, which matters when a patch has many.
- **"Note not found" for a note added in the vault folder** (#80) until the page was loaded again. The page now reads
  the notes again as soon as a change from outside shows up, and once more before it says a note is missing.

## [3.5.1] - 2026-12-28

Small fixes for what turned up in the first days of 3.5.0. Thank you, @ast0ne1, for trying every part of it
and writing down what was off!

### Fixed

- **An open note kept its old text** after an approval or an agent's change (#71), when the agent had written the
  path with a `/` in front. A change now always goes by the path the note has in the vault. A tab that slept or
  lost its connection reads its open note again when it is back.
- **The Backups page said 4 KB for Mnemo** where the backup had 242 (#73): the newest data was still in the log
  beside the database. Both databases now show the size of what is in them, on the Storage page too.
- **The list of models**: where a context limit comes from has a line of its own and no longer runs into the
  reply limit (#69).
- **The names beside the sidebar's icons** wrap to a small box instead of one long line over the page.

### Documentation

- A backup folder outside the data folder under systemd, step by step (#73), in the deployment guide.

## [3.5.0] - 2026-12-27

A new year, a new Memora. Agents can ask you before they change a note, Mnemo and backups run on a
schedule, webhooks tell other apps that something happened, search forgives typos, and chats carry far
fewer tokens. Your notes stay the plain files they are.

Many of these started as ideas and reports from @ast0ne1. Thank you!

### Added

- **Agents that ask first** (#71). A new access level between reading and changing: what the agent wants to
  change waits until the owner approves or rejects it, with every changed line on screen. An approval
  covers exactly what was shown; a note that changed since is shown again first. Agents get
  `list_approvals` and `withdraw_approval`, and say in `why` what a change is for. They wait on a page of
  their own, Approvals, under Agents in the menu.
- **Mnemo on a schedule** (#72): saved prompts that run every day, week or month. What each run did is a log on
  the schedule's page, apart from your chats. A run
  only reads unless it is allowed to ask for or make changes, and stops at a token limit. Each can have its
  own model. It goes by the
  clock of this device, of another city or of an offset such as UTC+7. Schedules has its own page, in
  Mnemo's sidebar: a list, and a page for each with what it does, how it went and its results. A run
  going on shows live, with Stop; each run has the notes it used and where its tokens went. Mnemo can
  look up earlier runs when a job builds on them, and only then. A History tab has the runs of all
  schedules, and typing `/` in a prompt offers your skills.
- **Backups of what you choose** (#73): settings and agents, Mnemo, notes and files, earlier versions, each in or out.
  They run on a schedule, to a folder of your choice, or right now from the same form. They stay by number, for
  some days or until you delete them, and one can be kept for good. Each is read back before older ones are
  deleted, and nothing is written when the drive is not connected. The page shows what every backup holds and
  until when it stays.
- **Backups with a password of their own.** All of it is encrypted (AES-256), note names included, and the stored keys
  go in only then. Any program that opens such zips opens it with the password; without it nobody does.
- **Restore**, in the browser, in the console (`/restore`) and with `memora-cli db restore`, also from another Memora: from
  a backup in the list, a file on your device or one on the server. Pick the parts, say what happens to the
  notes that are there (add what is missing, go back where they differ, or exactly the backup), and keep your
  sign-in or take the old one. The server starts again by itself. What was replaced is kept, and the notes folder,
  address and port of the server stay as they are.
- **Select several notes and folders** in Structure, Folders and Notes, from the ⋯ menu, with Ctrl or ⌘ and a click,
  or in the console's `/folders`: move them, tag, pin, copy their paths, ask Mnemo about them or move them to the
  Trash, with one Undo for a move. Every row of Structure has its ⋯.
- **Webhooks** (#74): Memora tells your phone, a chat, an automation or a program of yours what happened. They have a place of
  their own in the sidebar. Pick the app and fill in only what differs for you: Memora checks each part, puts the address
  together and writes the message the way that app reads it; any other address gets JSON signed like Standard Webhooks.
  Tick whole categories or any of 44 events, say whose doings count (you, all agents, only some, all but some, changes
  from outside Memora) and in which folders, and what a message may say. It goes out at once or as a summary every few
  minutes. Each has a key of its own to show, renew with some overlap, revoke or delete, and headers of your own. The
  address, key, token and headers are stored encrypted, and a note hidden from any agent is never named. The guide is in
  the documentation.
- **A link opened while signed out** leads to its page after signing in, on every page of the app.
- **Certificates of your own** (#70), in Settings, Certificates, and with `/certificates` in the console: Memora connects to
  model servers and webhooks whose certificate you or a private authority made. It gets the certificate from the server or
  reads your file, you compare the fingerprint and say for which servers it counts. Self-signed ones work too.
  `MEMORA_CA_FILE` does the same from the environment. Certificates are always checked.
- **The other way round**, the same page looks at the certificate of Memora's own address. When it is one of your own, it
  offers the file and says how the computers of your agents come to trust it, and New agent says so before its steps.
- **Titles in every list agents get** (#75): `search_memory`, `list_memory`, `find_similar` and the other tools that name
  notes give the title when it says more than the file name.
- **Search looks at cards, lanes and headings**, says which one it found, and has the documentation in the same box and,
  with `docs: true`, in `search_memory`.
- **Tools on demand.** Mnemo and its sub-agents see their most used tools and open the others by
  group with `find_tools` and `use_tool`. On a clean install the tools of a request go from
  about 16,000 tokens to about 3,400. The list never changes during a chat, so a provider's
  prompt cache keeps working. Off in Settings, Mnemo, What Mnemo can use.
- **The same for agents over MCP**, per agent (off unless you switch it on), on the agent's page
  or with `/api/keys/tool-list`. A tool run through `use_tool` obeys the same scopes, tool list,
  switches and privacy rules, and shows in Activity under its own name.
- **Chats fold by day:** Pinned, Today, Yesterday and older groups open and close, in the sidebar and on All
  chats. A chat has a name from its first message. All chats shows what kind each is, its title, the last
  message and where it was started. View all chats is at the foot of the list, Appearance among the icons
  beside it.
- **A reply shows that more is coming:** a cursor and the shade of the next lines stay at its end until it is done. The chat keeps
  to the end through tables, code and pictures, until you scroll up.
- **Mnemo keeps its plan true:** in long jobs it is shown the plan as it stands every few steps, and a wrong step
  number is answered with the plan.
- **Chat memory shows its parts:** instructions, tools, your messages, answers, tool results and
  pictures, with what the chat has sent, read from cache and written so far, sub-agents included. Each
  part says where it comes from, and what the provider or Memora adds by itself is told apart.
- **Token use** in Settings, Mnemo: per day, model and job, deleted chats included.
- **Limits and abilities per model** (#69): context limit, reply limit, and whether it reads
  pictures, uses tools, thinks or makes pictures. A setting belongs to the model at that
  provider and stays through Refresh models.
- A chat model that makes pictures itself is used for `generate_image` when no image model is
  set: OpenAI's chat models through their image tool, others that report or are set to do it.

- **The console (`memora-cli`) catches up.** `/approvals` shows what agents want to change, line by line, to
  approve or reject, with the history and the choice per agent. `/schedules`, `/webhooks`, `/backup auto` and
  `/outside` do what their pages do in the browser. `/mnemo usage` shows the tokens of the last 30 days, and a
  model's limits and abilities can be set in `/mnemo setup`. `/keys` can let an agent ask first.
- **Your notes in the console.** `/find`, `/note`, `/folders`, `/tags`, `/pins` and `/links` search, read, move,
  tag and link them, and open them in your own editor. If a note changed while you wrote, it asks, and can
  keep both changes. `/boards` and `/due` show lanes and cards as text, to add, tick, move and archive.
  `/history`, `/trash`, `/privacy` and `/image add` do what their places in the browser do.
- **Agents, Mnemo and the server in the console.** `/needs` lists what waits for you, and the start screen says
  so in a line. `/keys` renames, shows and renews keys, `/access` works even when you are locked out of the
  browser, and `/activity ai` shows what each AI did. `/mnemo` has the chat commands of the browser, and the
  first Ctrl+C only stops a reply. `/backup list`, `/storage`, `/settings`, `/sessions`, `/mnemo about` and
  `/news` complete it.

### Changed

- **Search forgives.** Slips, missing accents, two words written as one and other forms of a word find the note, and a
  question in plain words does too: rare words count, common ones hardly. It says what it searched for. Chats, boards,
  the Trash, folders, tags, tools, models and every other list you can search look for the words in any order and forgive
  the same way. The tools of agents and of Mnemo search with the very same
  function as the boxes in the browser, tags and tools included. All of it is plain matching on your server, without a model.
- The notice about a newer version can say what that version brings, in your language.
- **Token use** shows today, 7, 30 or 90 days or all time, by model whoever serves it, or by provider with its
  models. Days follow the server's clock instead of UTC.
- Point at a bar in **Token use** for its numbers and models. What a provider read from its cache is found under
  every name servers give it, and a dash stands where the provider does not say.
- Backups, Storage and Images count and round sizes the same way.
- Chat memory counts everything that is sent, names and descriptions of tools included (#69),
  and corrects itself with what the provider counts.
- A model whose provider does not report its limits gets the ones its maker documents, or those of
  the same model at another provider, before Memora falls back to 32k.
- Claude requests use Anthropic's prompt cache, so the tools, the instructions and the chat so far
  are not paid in full at every step.
- Mnemo's own instructions are less than half as long.
- Settings, Mnemo is split into tabs: models, jobs, behaviour, about you, tools and token use.
  Providers and models are lists with one line each, and the models start with the pinned ones and
  can be narrowed to one provider.
- **A new sidebar.** Five icons stay where they are, and the panel beside them changes with where you are:
  the Library with boards, tags, pins and folders, or Agents with approvals, activity and your
  agents. Mnemo has its own icons (New chat, Search, All chats, Activity, Schedules) and its chats in the
  very same frame, so going there no longer changes the layout. A button above Settings switches between light and dark. Folders get most of the height. Closed, only the icons stay, and the panel opens over
  the page when you point at one. Tools and Access rules moved there from the account menu.
- The sidebar and every page share one background, white in light and near-black in dark.
- On phones, Folders and Activity in Brain, Graph and Canvas stay in place under the search and open as
  a sheet from below; the one that is open is filled in.
- On phones, Memora opens with the Overview instead of the 3D brain, which is lighter. The brain is one tap away.
- On phones, Mnemo's menu is the same sidebar as everywhere: its icons with the chats beside them, as on a computer.
- **Approvals** has a second tab with every agent: what it wants to change is refused, waits for you
  or goes through. An agent that was refused a change can be let to ask first from Overview.
- **An approval no longer replaces newer text unseen.** When the note changed while it waited, both changes are kept.
  If they are in the same place, Memora asks before the newer version goes. Approvals follow a note
  that is moved or renamed.
- **Approve all** approves what waits in one go and leaves out what would replace a newer version. A
  **History** tab lists every change you approved or rejected.
- **Tools** says what its switches mean and who has each tool. A tool that is off there does not exist for
  Mnemo and the agents: a call answers `unknown tool`, and an agent's Access page shows it as gone.
- **Notes opens on Structure**, before Folders and Notes. Folders there stay open until you close them, a
  row only opens and closes its folder, and the arrow at its end goes to the folder.
- **All chats and Mnemo's activity are pages of their own**, at `/mnemo/chats` and `/mnemo/activity`. The chat
  lists show All, or what you pick under Filter: chats, notes, boards, folders, one or several.
- On phones, a tap on the path above a note or a folder unfolds all of it, a step per line, to jump to any
  folder on the way. A long path is shortened in the middle.
- An agent's page has a **Timeline** tab beside Activity.
- **Needs you** and **New changes from outside Memora** have a page of their own, behind Show all. Needs you
  lists everything that waits for you and what you put off, to bring back one by one. Changes from outside
  are sorted by folder, with tabs for new, moved and deleted, a search, and Mark as seen for one, a folder
  or all. The sidebar shows the first three.
- **Tabs no longer need a sideways swipe.** On an agent's page and in Settings, Mnemo, tabs that do not fit
  become one button that names the open tab and unfolds the others below it.
- **Fewer holes when the window gets narrower.** In Activity, the cards sit beside the list only while both fill
  their column, and end together below it otherwise. Due on Overview gives a column only to what has cards.
- Pointing at Brain in the sidebar offers 3D, Graph and Canvas. The agents in the sidebar show their app and
  can be sorted by last activity, name or app.
- Section names in Settings slide in and out.
- An agent's Settings tab has two columns of the same height, with the danger zone in place.
- A double click in the sidebar no longer starts a rename, which the folder opening or closing
  used to interrupt. Rename from the right-click or "..." menu, or with F2.

### Fixed

- Activity said "1 problem" for a change approved within seconds of being asked for.
- On phones, the text of an error in Mnemo's chat was squeezed beside its buttons.
- On phones, Approve and Reject under a long change were hidden behind the bar at the bottom. On
  tablets, Mnemo's round button covered Save on an agent's Access page.
- Console: `/db delete-backup` never saw the name of the backup. Ctrl+C or a closed terminal now signs the
  console's session out. The help no longer says that one wrong code voids a setup window.
- Console: a refusal no longer ends a chat with Mnemo, archived chats are no longer mixed in with the others,
  and the security log names every event in plain words. `/vault` switches a running server at once.
- In a narrow window, the bar of Brain, Graph and Canvas ran under the open Folders or Activity panel. The
  panel now opens below the bar.
- A request that is too long for its model is shortened and sent again. The limit the provider
  names is remembered for that model.
- A long job no longer outgrows its model: the oldest tool results of the reply make room.
- A sub-agent on a model without a reported limit no longer assumes 32k.
- Full screen on the Brain page stays on while you switch between 3D, Graph and Canvas.
  Before, it closed, or left the page visible but impossible to click. Opening any other
  page leaves full screen.
- Graph is no longer black in full screen, and its keyboard shortcuts work there (#68).
- A note opened after a "not found" page no longer has its Sources and links cover the screen.
- A note could stay on "Note not found" when it was opened again from another page. It now always opens.
- Under a reply of Mnemo, Related no longer lists a source written in words as if it were a note.

## [3.4.4] - 2026-12-24

Every note can say where it comes from, agents can highlight what matters and explain it,
and the newest OpenAI models work in Mnemo without knowing which API they need.

### Added

- **Sources.** A note has a Sources list under it: web links, notes, file paths or a few
  words ("recap of Monday's call"). It lives in the note's own frontmatter (`sources:`), so
  it stays plain Markdown. Every tool that writes notes takes `sources`, every agent and
  Mnemo are asked to fill it in, and you can add or remove sources by hand. An agent can be
  set to **always give sources**, on its page or for all of them at once from Needs you on
  the Overview: a note it saves without any shows "-" and "Source not verified yet".
  Nothing is ever refused.
- **Highlights** in any colour, in notes and in Mnemo's answers: `==text==`,
  `=={blue}text==` or `=={#60a5fa}text==`. With a meaning, `=={blue: why it matters}text==`,
  a highlight gets a small number and the note ends with the list of what each one means.
  `=={underline}text==` and `=={underline red: due Friday}text==` draw a line under the text
  instead. Agents can use the new `highlight` op of `patch_memory`; in the editor it is a
  button and Ctrl+Shift+H, or Ctrl+U for a plain underline.
- **Extra high** and **Max** thinking for the OpenAI models that take them.

### Changed

- New OpenAI providers use the Responses API. OpenAI-compatible servers still start on
  Chat Completions ([#66](https://github.com/Codrihub/memora/issues/66)).
- **Test** on a provider also asks the model you use there for a short reply, the way a
  chat does, so a model that lists fine but cannot answer is found before you write to it.
- Reasoning that OpenAI returns sealed goes back with the next step of the same task, as
  OpenAI advises, so the model does not start its thinking over after every tool call.
- **Contents beside a full-width note** has a panel of its own on the right, with its own
  scroll and a close button. It used to open as a popup over the text. It glides in and
  out, and can sit on the left or the right: a button in the panel swaps the side, and
  Reading settings (Aa), Layout has the same choice for every text width.
- **Links, Mentions, Images and Details** open in the note's place, with the room of the
  whole page and a way back, on every screen. In Contents they are a short menu under the
  outline; they used to unfold inside that narrow column.
- Settings, Version looks for a new release when you open it. It could be up to six hours
  behind.

### Fixed

- **Web addresses in notes are always links**, with or without Markdown around them, in the
  reader and in the editor, and a click opens a new tab. Only `[text](address)` used to work.
- **GPT-6 and other newer OpenAI models answer in Mnemo** when the provider is set to Chat
  Completions: when OpenAI says that a model needs the Responses API, Memora goes there by
  itself and remembers it ([#66](https://github.com/Codrihub/memora/issues/66)).
- The thinking level now reaches GPT-6 and newer models, and **Off** is sent as such to the
  models that can stop thinking and hidden for those that cannot.
- When a fallback model takes over, the thinking level is fitted to that model.
- A provider shows one result, the latest: a failed Test no longer stays beside a refresh
  that worked, and changing a provider clears it and reads its models again
  ([#65](https://github.com/Codrihub/memora/issues/65)).
- `list_images` finds the pictures a note shows from a sub folder (`![](img/a.png)`), and
  those pictures know which notes use them.
- Frontmatter lists written one item per line (`tags:` with `- a` below it) are read as lists.

Thanks to @ast0ne1 for the two reports with their causes worked out.

## [3.4.3] - 2026-12-22

Activity tells what each AI did and shows the text it changed, every folder can be
handed to Mnemo, and every message in a chat shows when it was said.

### Added

- **Ask Mnemo** on every folder and sub folder, beside its other buttons (a row of
  its own on phones): it opens a new chat with that folder attached. It used to
  hide in the folder's menu.
- **The time of every message** in a chat with Mnemo: point at one of yours or at a
  reply to see when it was said (14:05, Yesterday 14:05, 20 Nov, 14:05). On touch
  screens replies always show it, and yours show it on a tap. Yours used to say
  only how long ago, and replies nothing.

### Changed

- **Fleeting chat** fills the page instead of sitting in a dark box on top of the
  scene: the lights go out, and the scene behind the chat turns to its night side
  without colour, edge to edge, in light and dark mode. The explanation is one
  line, the dashed frame and dotted pattern are gone, and the status bar of a
  phone follows.
- **The note that asks for a star** is a small card that stays until you answer
  it: **Star**, **Share** or **No thanks**. It used to close by itself after five
  seconds, before many people had read it. Steam over a cup of tea gathers into a
  star and drifts apart again, a few times, then rests (it stands still for
  reduced motion). The card steps aside on Mnemo, the maps and while you write,
  and an answer in one tab counts for all of them.
- **Activity tells what happened** instead of counting it. One sentence sums up the
  days you picked; a bar per day picks a day; a line per AI shows when it worked, in
  full colour when it changed notes and lighter when it only looked. Below, each
  stretch of work is one entry in plain words with the notes it changed. Open one to
  read the text it added and removed, note by note, and go back to before it. An
  agent's own Activity tab and Mnemo's page work the same way, with a line per day.
  Timeline, filters, problems, agents and the most touched notes are still there.
- **The buttons back to the top** (and down to the latest message in a chat) are
  solid and easy to see in light and dark mode, the same on every page. A ring
  around the one to the top shows how far down the page you are.
- **Needs you** on the Overview keeps its size: it shows two things and **Show all**
  opens the rest in a panel that scrolls.
- **The chat list** of Mnemo keeps a roomier width on desktops: it no longer gets
  narrower than 412 px, can be dragged up to 600 px, and its edge can be dragged
  in a fleeting chat too.

### Fixed

- Activity no longer says that a change **did not work** when the agent had read the
  same note a few seconds before changing it.
- The summary on Activity follows your AIs live. It used to wait for a reload.
- The link `/mnemo#fleeting-chat` opens a fleeting chat again.
- Mnemo's name on the Activity page and the Overview opens what Mnemo did on a page
  of its own (`/activity/mnemo`), not inside the chats.
- **Images in Notes** shows every image of a folder and its sub folders, and all of
  them in **All notes**. It only looked at the folder itself, so All notes was
  nearly empty while Settings listed them all.
- The layout switch in Notes always marks one choice, clearly in dark mode too, and
  every folder and tab starts on the notes: once images were picked, other folders
  opened without their list of notes, as if they were empty.
- Clicking a tab in Notes no longer leaves a keyboard focus ring around it.
- **The clock of a reply** in Mnemo no longer vanishes while the model thinks and
  comes back at 0: one clock runs from the start of the reply to its end, whatever
  the step, also after you leave the chat and come back. It says **Writing** while
  the answer comes in.

## [3.4.2] - 2026-12-22

A proper phone layout for every page, notes that read like a printed page and can
carry a cover, notices that keep out of the way, and drawn scenes behind your
chats with Mnemo.

### Added

- **Scenes behind the chat:** eight drawn backgrounds for Mnemo (Alpine lake,
  Sea, City, Dunes, Meadow, Misty forest, Planet and ASCII sea), day in light
  mode and night in dark mode, with water, clouds, rain and lights that move.
  They stand still for reduced motion, pause when the tab is hidden, and step
  back once a chat has messages. They replace the plain tones and patterns;
  **Plain** is still there.
- **Covers for notes:** one of the eight scenes, a plain colour (ready-made or any
  other from a colour wheel) or a picture of your own on top of a note, with the
  folder's icon on its edge. Choose it with **Cover…** in the note's menu, or on
  the page while you edit. It is kept in the note's frontmatter as one line,
  `cover: sea`, `cover: "#dfe5ec"` or `cover: harbour.png`, so agents and other
  editors can set it too. A cover picture moves with its note.
- **A bell in the top bar** turns the agent pop-ups on or off on this device.
  Agents you silenced one by one in Settings stay silent when it is turned back
  on, and messages about your own actions always show.

### Changed

- **Phones:** every page has a layout made for phones.
  - Notes: the folder title and its buttons share one row, filters scroll in a
    row of their own, and **New note** and **New board** fit side by side.
  - Boards: sort, folder and status filters are readable again, and card and
    lane buttons are easier to tap.
  - Pages with their own actions (**Continue** in New agent, **Save access** on
    an agent, **Save** in the editor, a selection on Canvas) show them in place
    of the bottom bar, so there is one bar at a time. New agent lists the apps
    in one column.
  - Brain, Graph and Canvas: folders and activity open as sheets with the map
    in view above, and a note you tap opens folded first.
  - Mnemo: the new chat screen fits without overlaps, and the menus are solid
    sheets from the bottom.
  - Overview, Activity, Tags, Trash, Settings, Docs, Welcome, the language list
    and the sign-in pages: larger tap targets, text that no longer clips, and
    fields that do not make the page zoom.
- **The bottom bar** on phones has **Boards**, with Brain in the middle.
  Activity moved to **More**.
- **The floating Mnemo button** keeps to a corner on phones and makes way: it
  steps aside while you scroll down, and stays off maps and pages with a Save or
  Continue bar.
- **Notices** come in from the top on phones and tablets, clear of the message
  box, the bottom bar and the buttons of a page, with bigger buttons and a swipe
  up or sideways to dismiss. Longer messages stay longer, errors show in full,
  and nothing counts down while the tab is in the background.
- **Tablets:** the sidebar rail shows every page in landscape, toolbars no longer
  break into uneven rows, and small buttons are easier to tap.
- **Notes read like a printed page:** each note is one clean sheet with its title
  and headings in a serif face, Contents on the left and its details on the
  right. **Contents** lists the outline first, then Links, Mentions, Images (of
  the note or of its folder) and Details, as sections you open when you need
  them; the two rows of tabs are gone. Reading settings still set the width: at
  Wide the details move into Contents, and at Full the page fills the window.
  On tablets Contents floats under its button, on phones it opens as a sheet.
  Prefer the app's own face for headings? Pick **Sans** in Reading settings,
  Headings.
- **Menus are solid** on every screen, so the page no longer shows through.
- **Mnemo's replies and logo** lost their blur and glow.

### Fixed

- The first message of a chat no longer starts beside the model picker, where a
  long one was covered.
- The About you field in a new chat follows the theme and has the same rounded
  look as other fields.
- Writing in the Canvas editor no longer draws a frame around the line you are
  on.
- A note's properties no longer make the editor scroll sideways on phones.
- A `---` inside a frontmatter value, such as `title: a --- b`, no longer cuts
  the frontmatter short when a tool edits the note. Reported and first fixed in
  Codrihub/memora#62.
- Cards no longer accept days that do not exist, such as February 31
  (Codrihub/memora#62).
- Memora's own files in the vault (locks, folder looks, the event log) are
  written whole, and a symlink in their place is never followed out of the vault
  (Codrihub/memora#62).
- `docker-compose.yml` runs the current release by default; it still named 3.0.0.
- **Hide the Mnemo button** is listed once in the account menu.
- The empty Trash page keeps its margins when the sidebar is folded.
- The chat list shows the last message as plain text, without `**` and other
  Markdown marks.
- **Embed in a note** and other note pickers keep their rows apart when many
  notes match.

## [3.4.1] - 2026-12-22

Safer saves, ready-made agent permissions, backups that cover Mnemo, and a
calmer, more solid look, most of all in dark mode.
Parts of this release build on Codrihub/memora#59.

### Added

- **Ready-made tool lists for agents:** **Reader** (reads only), **Notes**
  (reads and edits notes and boards) and **Boards** (reads notes, works on the
  cards and lanes of existing boards) sit right in the access step of **New
  agent** and in every agent's permissions. More than one can be picked: the
  agent gets the union of their tools and scopes, and all three together is
  **All tools** (every tool, new ones included). Click toggles a list; right
  click, Delete or Backspace takes it off. Over the API, `POST /api/keys`
  accepts `preset` (`reader`, `notes`, `kanban` or `full`) and
  `GET /api/keys/presets` lists them.
- **18 more apps in New agent**, each with its own logo, steps and
  technical details: Hermes Agent, OpenClaw, Cline, Kilo Code, opencode, Amp,
  Goose, Kiro, Antigravity, Junie, Qwen Code, Kimi Code CLI, Trae, OpenHands,
  LM Studio, Cherry Studio, Le Chat and n8n. Setups always ask for the
  streamable HTTP transport where an app would otherwise fall back to SSE;
  Trae, LM Studio and Cherry Studio get a one-click install link that opens
  the app itself. The app step is grouped into Sign in, Coding agents, Chat
  and desktop apps, Automation and Other app, and the search also finds apps
  by maker. Activity recognises the new apps by their client name.
- **Backups from Settings:** a new **Backups** section in Settings makes a
  backup of the server database and Mnemo in one click (the same backup as
  `memora-cli db backup`, kept in `state/backups/` with the newest 10 kept),
  lists the backups on the server and downloads one as a zip after you enter
  your password; **Back up and download** does both in one go. A backup can
  be deleted, or every backup at once, after your password too. A backup made here never includes the key seal, so a
  downloaded copy cannot unseal stored API keys. Over the API:
  `GET /api/backups`, `POST /api/backups` (session or `admin` key) and
  `POST /api/backups/download` and `POST /api/backups/delete` (signed-in
  owner, with the password on every call; an API key is refused). On the
  server, `memora-cli db delete-backup NAME` (or `--all`, also `/db
  delete-backup` in the console) asks for the owner's password as well,
  even as root. A restore still runs on the server with
  `memora-cli db restore`.
- **`db backup` covers Mnemo:** Mnemo's chats, providers and models
  (`assistant.sqlite3`) are saved beside the backup as
  `<backup>.mnemo.sqlite3`, and `db restore` puts them back (the replaced
  database is kept in `state/backups/`). The key seal (`key-seal.bin`) stays
  out of backups unless `--with-key-seal`, so a copied backup folder cannot
  unseal stored API keys; the final backup before an uninstall always
  includes it, and the uninstall stops if it could not be made. A restore
  puts the backup's key seal back with its database and keeps the one it
  replaces beside the replaced database. If Mnemo's database or the key seal
  cannot be copied, the backup of the main database still stands and the
  reason is shown. Rotation removes the files beside a removed backup.
- **Links in tool answers:** notes and folders that MCP tools and Mnemo
  return carry `url`, the web address that opens them (`/node/<path>` for a
  note, `/nodes/<Folder>/<Sub>` for a folder), absolute when the server knows
  its public URL (`MEMORA_BASE_URL`, else the address the MCP request came
  in on), so an agent can hand you a link to open in a new tab.
- **An address for every folder:** each folder of the Notes page opens at
  `/nodes/<Folder>/<Sub>` (every segment URI-encoded, the same address tool
  answers give). The address bar follows you into folders (Back and Forward
  work), the tab rides along as `?view=folders` or `?view=structure`, and a
  reload or a pasted link opens the same folder. Addresses are read one
  segment at a time; encoded slashes, `.`/`..`, empty segments, backslashes,
  drive letters and control characters are refused, and a path is only
  matched against the real tree. Folder menus have **Copy link**.
- **Structure tab:** Notes has a third tab beside Folders and Notes: the whole
  folder tree on one roomy page. A folder opens to its subfolders, then its
  notes with their modified time. Opening a folder closes any open sibling and
  everything in it, so one folder is open per level; children are drawn only
  when opened and long note lists come a page at a time. Arrow keys, Enter
  (Shift+Enter opens the folder's page), Home and End move through it, a
  folder's name opens its page, and the open branch comes back with Back.
- **Pinned page:** `/pinned` lists every pinned note, board and folder with
  its folder, type and when it changed. Click to open, unpin from the row
  (with undo), move up or down (Alt+↑/↓). **See all** in the sidebar's Pinned
  section and the search box lead there.

- **Where a chat started:** Mnemo's chat list, All chats and the chat
  header show whether a chat is a normal chat or was asked from a note, a
  board or a folder: an outline icon and its name, a link that opens it. The
  chat keeps it (`origin` on `GET /api/assistant/sessions` and on a chat;
  `POST /api/assistant/sessions` takes `origin`), it follows the note when
  the note moves, and chats from before count as normal chats (or as from
  their note or folder, as their scope says).
- **Refresh models:** each provider in Settings, Mnemo has a **Refresh
  models** button (it was **Fetch models**) that reads the provider's model
  list again and says how it went: how many models, or the error in plain
  words. A provider is refreshed by itself when it is first connected (added
  with a working key, or given a key it lacked). The model picker in a chat
  has **Refresh models** beside **Manage models and providers**: it refreshes
  the providers in use and fills the list in place, without leaving the chat.
- **Canvas editor:** notes are edited the way they look. Headings, lists,
  tasks, quotes, code, tables, pictures, embedded boards and frontmatter
  properties appear as they read, and the note is still saved as plain
  Markdown. Each block is kept as it was written and only the blocks you
  change are written again, so opening and closing the editor never changes a
  file (CRLF line ends, spacing and unusual Markdown included). Type `/` for a
  block menu, `[[` to link a note and `@` to mention Mnemo; Markdown typed as
  usual (`# `, `- `, `[] `, `> `, ` ``` `, `---`, `**bold**`, `*italic*`,
  `~~strike~~`, `` `code` ``) turns into formatting. Links to notes, tags,
  mentions and pictures are chips that open, edit or remove with a click or a
  tap. Blocks can be dragged, turned into another kind, duplicated or edited
  as Markdown in place; tables get cell editing, code a plain code field.
  Paste keeps Markdown and turns copied web pages into clean Markdown, pictures
  can be pasted or dropped, and undo covers every block. **Markdown** in the
  editor bar shows the saved text instead (remembered on this device); a
  board's own Markdown always opens as text.

### Changed

- **Atomic saves:** notes, images and boards are written to a hidden temp
  file, synced, then swapped in, so a crash or power cut never leaves half a
  note. Symlinked, hard-linked and read-only notes, notes owned by another
  user, and folders Memora may not create files in are written in place as
  before. A full disk fails the save and leaves the note as it was. Temp
  files left by a crash are removed at the next start and never reach the
  vault history. A save that changes nothing no longer makes an empty
  history commit.
- **The Notes agent list includes everything Reader has:** the logs,
  events, presence, digest and folder details that Reader could use are now
  part of **Notes** too.
- **Vault work runs off the async workers:** note, folder, trash, history,
  board, image, pin, event and log requests run on the blocking pool, so a
  slow disk or a long git commit no longer stalls other requests. Writes still
  go one at a time, as before.
- **Failed history commits are logged** instead of being ignored (a commit
  with nothing to record is not a failure).
- **One search everywhere:** the search box (Ctrl K), All notes, the
  finder in Brain, Graph and Canvas, the note and board pickers and a card's
  Linked notes now use the same search and show the same result row: the
  title with the match marked, the folder, why the note matched (name,
  folder, tag or text) and a snippet. The same words find the same notes in
  the same order in every box. Notes are ranked by name first (exact, starts
  with, contains, every word), then folder, tags and frontmatter, then text;
  ties go to shorter names, then newer notes. `in:folder` and `#tag` filters
  work in every box. `GET /api/search` takes `limit` (1-100) and `folder`,
  and returns `total` and each hit's `matched`; MCP `search_memory` ranks the
  same way and also searches folders, tags and frontmatter.
- **A roomier All chats:** the All chats page uses the screen. On a desktop
  each chat is a row with its title and last message, where it was started,
  its model and when it was last active, under column names; tablets fold the
  model under the title, and phones stack it all in one column. Opening,
  renaming, pinning, archiving, deleting, selecting and search work as before.
- **Every agent is named by you:** the **Agent name** field comes before
  the agent is made for every app in New agent: sign-in apps (Claude,
  ChatGPT, Le Chat), one-click apps, command and copy apps and Other app. A
  sign-in app's agent takes the typed name and access as soon as it
  connects, instead of the app's own name with every tool. Going back to the
  name step after the agent is made shows the same form, and **Continue**
  saves a new name or access. The access step offers **All tools**
  (recommended), **Can only read**, the ready-made lists and **Custom…**,
  which starts from what is picked.
- **Boards that are easier to read and use:** each card shows its text with
  a row of small property chips under it: the due date (Today, Tomorrow or
  the date; red when overdue, amber when due today, in the board's own date
  colours when it sets them), the time, checklist progress `2/5`, its tags,
  and the linked notes and `@name` mentions that end its first line. Lane
  headers are quieter (name, count, a **+** for the top of the lane and ⋯).
  Dragging leaves a tinted slot where the card or lane will land while the
  others glide out of its way.
- **Add cards right in the lane:** **Add a card**, the lane's **+** and N open
  a box in the lane: Enter adds the card and keeps the box open for the
  next, Shift+Enter starts a new line, Esc closes, and the pencil opens the
  full card panel with what was typed.
- **Card panel:** a click on a card (or Enter) opens it in a side panel on
  desktops and a full sheet on tablets and phones: the title large, then
  Status (lane and done), Due, Time, Tags, Linked notes, Assignee (the
  `@name` mentions) and Color as rows you click to change, then the
  checklist and the card's notes (the lines after the first). J and K, Alt
  with ↓ and ↑, or the arrows in its header open the next or previous card,
  saving this one first. Mentions are written as `@name` in the card's text
  like tags and links, and a card nobody changed is saved byte for byte.
- **Find and filter on a board:** the board's own page has **Find a card**,
  a **Filter** (done or not; overdue, today, the next 7 days or no date; any
  of the board's tags) and a **Compact cards** switch (the first line and
  chips only; the same as Compact spacing in Aa). Filtering hides cards on
  screen only. On a phone the lanes show as a row of names with counts to
  jump between.
- **Boards page gallery or list:** two buttons switch the Boards page between
  cards and a list of rows (name and folder, lanes and cards, progress, due
  chips, last change), kept on the device; boards also count cards due soon
  (today or the next three days). Board previews in the Mnemo chat and board
  links in notes use the same chips.
- A backslash before a Markdown character (`\*`, `\_`, `\[`, `\#`, `\~`, …)
  now shows just the character when a note is read, instead of showing the
  backslash too.
- **A calmer dark mode:** dark mode moves to warm, neutral blacks. Buttons,
  the sidebar, Settings, the Mnemo button and the sign-in page are solid,
  without the lit gradients and coloured halos that read as a glow on a dark
  screen. Light mode is unchanged.
- **A mind at work in Your AIs today:** the panel on the Overview has a quiet
  ASCII picture behind the numbers, a head with a drifting cloud of thought,
  ripples of memory and ideas leaving it. It moves only while the panel is on
  screen and the tab is open, and stands still when the device asks for
  reduced motion. The chart and numbers are unchanged.
- **Needs you, plainer:** each item is a simple card with what happened, one
  clear button and **Later**, which puts it away like the old close button.
  The first item's button is the highlighted one.
- **Pick the look on Welcome:** the first step of the welcome has
  **Appearance** (Light, Dark or System) beside the language and server
  name. It applies at once, on this device, like Settings, Appearance.
- **A searchable language list:** the language button on Welcome and in
  Settings opens a drop-down with a search box instead of a grid of tiles.
  Type a language's own name, its English name or its code; arrow keys and
  Enter pick, Esc closes.
- **Tables that read like tables:** note tables have a light grid, a soft
  header row, and columns as wide as their text up to a readable width, then
  the text wraps. The cell you type in on the Canvas is tinted instead of
  underlined.
- **A calmer editor bar and Contents panel:** Canvas and Markdown sit in one
  even switch, the bar stays on one line on narrower screens, and the panel's
  Outline, Links, Mentions and Images tabs mark the open one in grey instead of
  a coloured box.
- **Tidier list tabs:** the Folders and Notes counts sit in small badges and
  big numbers get separators, so the three tabs keep the same width.
- **Less to read above the list:** the **Showing** row no longer repeats the
  folder you are in (it is already in the path and title); it only appears for
  a search or a filter.
- **Model menu actions in a list:** in Mnemo's model menu, **Manage models and
  providers** and **Refresh models** are two rows instead of two halves of
  one line.
- **New chat backgrounds for Mnemo:** the gradient backgrounds are gone. Pick
  a flat tone (**Plain**, **Paper**, **Mist**, **Sage**, **Lavender**,
  **Rose**) or a fine pattern in the text colour (**Dot grid**, **Lines**,
  **Graph**); each choice shows as a small chat. A background picked before
  this version opens as **Plain**.
- **Calmer search lists:** in the map search on Brain, Graph and Canvas, and in
  every shared note list, the matched letters are coloured instead of boxed,
  the picked row is grey instead of tinted, and rows line up on one grid.
- **A clearer ask for a star:** the Memora note (shown once after this update,
  and from **Share Memora** in the account menu) asks, in your language, to
  support the project with a star on GitHub if it is useful to you, with
  **Star on GitHub** as the main button.

### Fixed

- **Recent notes in the search box:** with nothing typed, the Ctrl K search
  lists recent notes one per row again instead of squeezing them side by side.
- **Searching in the Folders tab finds folders:** typing in the search box
  while on **Folders** no longer jumps to the Notes tab. It lists the folders
  at any depth whose name holds the text, and the box says **Search folders**.
- **A helpful "not found":** a note or folder address that does not exist
  (deleted, renamed, a typo) no longer covers the app with a page that only
  offers the Overview. Inside the Notes page it says whether a note or a
  folder is missing, shows the path, lists up to five close notes and folders
  from the search, opens the search box with the name, and offers **Ask
  Mnemo** with a ready question when Mnemo is set up. Other unknown addresses
  show their "page not found" inside the app's layout.
- **Welcome shows the server name you set:** opening the welcome again left
  **Name your server** empty even when the server already had a name. It now
  shows the current name; a server still on the default name keeps the field
  empty so the first visit asks for one.
- **Mnemo's thinking time no longer starts over:** leaving a chat while
  Mnemo is thinking (for the chat list or another page) and coming back, or
  reloading the page, showed the time from 0, and the finished reply showed
  only the time it was watched. The time now always counts from the reply's
  real start: every event of a running reply carries `run_ms` and a viewer
  first gets `clock {elapsed}`. The finished reply shows the time the server
  measured (`done.ms`, stored as `meta.took_ms`), the same whether it was
  watched or opened later.

### Developer

- `vault.rs` is split into `history`, `trash` and `zip`; Mnemo's chat
  handlers move to `assistant/sessions.rs`.
- CI runs the web UI checks (typecheck, `web/scripts` tests, and a check that
  the committed assets match a fresh build) and `tests/e2e.sh`.
- `serde_json` 1.0.157, which fixes RUSTSEC-2026-0649, RUSTSEC-2026-0650
  and RUSTSEC-2026-0659.
- The web UI builds with `vite` 7.3.8, which fixes GHSA-p4f5-76q4-ffq7 (only
  the development server was affected; the built app does not include it).

## [3.4.0] - 2026-12-05

See what changed in your vault outside Memora, a calmer map preview, real app
logos in agent setup, and Codex sign-in that works.

### Added

- **New changes from outside Memora:** notes and folders that appear, are
  deleted, moved or renamed in the vault folder by hand or by another app (a
  sync tool such as iCloud or Dropbox, a script, git) are listed in the
  sidebar, a whole folder as one row, until you mark them as seen. Mnemo and
  agents see the same list with the new MCP tools `list_outside` and
  `mark_seen` (89 tools in all) and are told about it when they connect (MCP
  `instructions`); a new Mnemo chat mentions how many changes wait, and **Ask
  Mnemo to sort these out** opens a chat with the request typed in. What
  Memora itself writes is never listed, the list starts empty for an existing
  vault, and nothing in the vault is moved or changed by it
  (`GET /api/outside`, `POST /api/outside/seen`, migration 9).
- **Delete agents for good:** Recently deleted on the Agents page has
  **Delete now**, which removes a deleted key at once instead of waiting for
  retention (`POST /api/keys/purge`; live keys are refused).

### Changed

- **Map preview card** (Brain, Graph, Canvas): one card, opened the same way in
  all three (a plain click in Canvas too), with a large title, a short meta
  line and tags, the note itself as the main content, Links to and Linked from
  as calm sections, and one action bar (Open, Focus, Folder, More). A first
  heading that repeats the title is left out.
- **Map top bar beside the card:** the bar fits next to an open preview card
  (labels drop and the search shrinks before filter and settings would slide
  under it), and on phones the search fills the bar. When the map is narrower
  than 780px (a tablet in portrait, a small window) the card opens as the
  bottom sheet used on phones.
- **Agent setup:** app tiles and agent badges use each app's own logo (Lobe
  Icons, MIT; see NOTICE), any other app keeps a plug. For Other app the key
  sits in the step that uses it, steps get a rail, and Technical details give
  copy-ready address, JSON, header, command and test; the key shows as dots
  until **Show** (Copy still copies the real key).
- **Kanban lane pager:** at the far end, back and forward step through the
  lanes already in view instead of doing nothing.

### Fixed

- OAuth sign-in from native apps such as Codex failed with "redirect_uri is not
  registered for this client": they register `http://127.0.0.1/callback` and
  ask for the port they open at run time. Loopback IP redirects
  (`127.0.0.1`, `[::1]`) now accept any port, as RFC 8252 requires; scheme,
  host, path and query must still match, other redirects stay exact, and the
  code is bound to the exact URI asked for, which the token exchange must send
  again with the PKCE verifier (#57).

## [3.3.0] - 2026-11-27

A full board view, clearer board cards, chat versions when you edit or
regenerate, and a link graph that keeps same-named notes apart.

### Added

- **Full board view:** a board page opens across the whole content area like a
  kanban app. Lanes grow with their cards and the page scrolls (no scroll boxes
  inside lanes); only the lane row scrolls sideways. The board bar stays at the
  top. A button in the board bar switches back to the compact view (remembered
  per device). Boards embedded in notes stay compact.
- **Edit and regenerate with versions:** edit a message you sent, or regenerate
  a reply, and the earlier try is kept as a version. A ‹ 1/2 › switcher flips
  between versions; the model only sees the version on screen. Existing chats
  are one version; the chat database gains nullable columns only.
- Answers to a Mnemo question show the question they reply to inside your
  message.
- **Show in brain:** a note or board page has a **Show in brain** button (in
  the ⋯ menu on phones) that opens the Brain with that note selected. The
  selected note is shared by Brain, Graph and Canvas: switching between them
  keeps it selected, and the address carries it (`/brain?mode=graph&note=…`),
  so a reload or a link opens it again.

### Changed

- Board cards on the Boards page adapt to any width: the title has its own
  space next to the ⋯ menu (two lines at most), lane names show only where they
  fit (numbers like "0 · " dropped, the full name on hover), boards with many
  lanes fold the rest into "+N lanes", and the footer wraps instead of cutting
  words.
- Board previews in Mnemo chat: lanes fold open and closed, the whole preview
  folds, an **Open board** button, and "in N notes" no longer slides off on
  phones.
- Mnemo: a wider chat list (minimum 340 px), a pin on every model in the picker
  to make it the default (the default is listed first), and thinking levels that
  match what the model supports (unknown models keep every level).

### Fixed

- Notes with the same name in different folders (such as `Index.md`) were one
  node in the link graph, so backlinks, `link_stats`, `get_hubs`,
  `get_neighbors`, `get_subgraph`, `find_path` and `get_isolated` mixed them
  up. The graph is keyed by path now, and links resolve with the same rules as
  opening them (#54). `/api/graph` and `get_graph` links name notes by path.
- Creating a note beside same-named ones (including the `Index.md` a new
  folder gets) no longer captures bare links that named another note: those
  links are rewritten to keep their target, as moves and renames already did.
- A link to a root note that a same-named note nearer the link would shadow is
  written `[[/Index]]`; a leading `/` on a bare name now means the vault root.
- Links inside `~~~` fences, longer backtick fences and fences in list items are
  no longer rewritten on a move or counted in the graph.
- Deleting a folder or moving its contents no longer makes case twins such as
  `Index.md` beside `INDEX.md`, and a folder can no longer be renamed or moved
  next to a folder that differs only in case.

## [3.2.2] - 2026-11-25

Two small fixes for boards and Mnemo.

### Fixed

- The lane list in the board pager (tap **2/9**) marked the current lane with an
  oversized check; it now uses the same small icon as the rest of the menu.
- Board previews in Mnemo chat showed a card's raw first line, with dates, tags
  and link brackets; they now show the plain card title.

## [3.2.1] - 2026-11-24

A polish release for boards: menus that fit where you are, a tidier lane menu,
calmer progress and due-date visuals, an archive panel, and checklist steps you
can tick right on the card.

### Added

- **Archive panel:** **Archived (N)**, a quiet link after the lanes and an item
  in the board's ⋯ menu, opens a side panel (a bottom sheet on phones) to find
  archived cards, restore one to a lane of your choice (the lane it came from by
  default), delete one for good after a second confirm, or restore all. Cards
  archived by Memora show the lane they left and the day.
- Checklist steps can be ticked right on the card with a click or a tap; the
  change is a normal save, with history and live sync.
- A quiet heads-up when a newer version is out: a small card slides down from
  the top (under the top bar) once per version per browser, at a calm moment
  (never during the welcome tour, a dialog, typing or with the phone keyboard
  open), stays about 12 s (paused while hovered or touched) and goes with ×,
  Later or a swipe up. "See what's new" opens Settings › Version. No backdrop,
  nothing is blocked, and nothing shows when the release check is off
  (`MEMORA_UPDATE_CHECK=false`). It replaces the warning toast shown at sign-in;
  the Overview card and Settings › Version stay.

### Changed

- Menus fit their place: a board's ⋯ menu no longer offers New note, New board,
  Turn into board or Embed a board; a note's ⋯ menu keeps Embed a board but no
  longer offers New note, New board or Turn into board. New notes and boards
  are made from folders, the sidebar, Overview and New.
- **Embed in a note…** searches first: a few recent notes, then the vault's
  search once two letters are typed, so opening it costs nothing.
- The lane menu is grouped (add a card; rename, colour as a row of swatches,
  card limit; move and duplicate; archive all with Undo, clear all with a
  confirm; delete lane at the bottom, archiving its cards first), and the card
  menu uses the same swatch row for its colour.
- Overdue cards get a warning stroke along their start edge and cards due
  today a softer one; the date chip stays neutral.
- Progress reads calmer: the lane bars on the Boards page and in board cards
  are flat (one solid fill on a baseline, no contrasting track), the done meter
  is a soft line, Mnemo's board previews use one thin bar, and card and lane
  shadows are softer. The Activity chart's bars got the same flat look.
- A lane's colour now tints the whole lane softly, with an accent along its
  header, in light and dark.
- Lane dots are gone. Every board's bar has **+** (Add lane) and a lane pager
  (‹ 2/9 ›, tap the number for a list of lanes) at the top right, on every
  screen; the end of the board has a lane-sized **Add lane** card; a mouse
  wheel over the board scrolls the lanes sideways. Long lane titles end in "…"
  and show in full on hover or a tap.
- **Aa (reading settings):** a side panel on wider screens (the page stays in
  view beside it) and a bottom sheet on phones; sections fold, one open at a
  time, and their heads show what is set; roomier spacing; choices never break
  words. **Reset all** now resets everything (notes and boards, the global
  settings and every note's or board's own), with Undo.
- The phone bottom bar is a clean floating capsule of icons (names as tooltips
  and for screen readers), the current page a solid accent circle.
- The archive toggle above the board is gone (see the Archive panel).
- The checklist boxes in the card form have a bigger target.

### Fixed

- Checklist steps on a card could not be ticked with a mouse or a finger.

## [3.2.0] - 2026-11-24

Boards you can run from anywhere: what is due across every board on Overview,
on the Boards nav item and in optional reminders; a menu, sort and filter on
the Boards page; a board you can drive from the keyboard; and Mnemo and agents
that know what is due. Obsidian Kanban compatibility is now checked against the
plugin's source.

### Added

- Overview has a **Due** section: open cards across every board that are
  overdue, due today or due in the next 7 days, each with its board, lane and
  date. A click opens the board at that card; the round box ticks it off right
  there, with Undo. It stays hidden while nothing is due.
- The **Boards** nav item shows how many cards are overdue.
- **Due date reminders** (Settings, Notifications), off by default: while
  Memora is open or installed, one browser notification when a card falls due
  and one a day while cards are overdue. The browser asks for permission when
  you turn them on; they follow the pop-up switch and never repeat for the same
  card and day.
- Boards page: every board card has a ⋯ menu with Open, Rename, Move to…,
  Duplicate, Color and icon… and Move to Trash; right-click on desktop and a long
  press on touch screens open it too, F2 renames and Delete trashes from the
  keyboard. Cards show the board's own colour and icon and how many cards are
  overdue.
- Boards page: sort by last updated, name, progress or next due date, and
  filter by folder or by boards with overdue cards, not done or done; the choice
  is kept on the device and the search box works with it.
- Board keyboard: the arrow keys move between cards and lanes (an empty lane
  takes the focus itself), Enter opens the card form, Space ticks, Alt/Option
  with the arrows moves the card and a screen reader hears where it went, N adds
  a card to the focused lane, Delete archives with Undo and ? lists the keys.
  Help & shortcuts lists them too.
- Due dates at a glance: on an open card a past date shows in a warning tint and
  today's date in a softer one. A board's own date colours (Obsidian Kanban's
  `date-colors`) are followed when it sets them, in the plugin's order.
- MCP `kanban_due` (Kanban read permission) and `GET /api/kanban/due`: open
  cards with a due date across boards, as overdue, due today and upcoming (a
  range of days), each with its board, lane, card id and date, so Mnemo and
  agents can answer "what is overdue?" and tick off or move those cards with
  the existing tools. `kanban_list_boards` also returns each board's `style`,
  the `due` dates of its open cards and its `date_colors`.

### Changed

- Moving a board or a note to the Trash from the Boards page, the board itself
  or the note lists shows a toast with Undo, and the Boards page and lists
  update at once after a delete, a restore or a rename.
- A card that shares its block id with another (Obsidian's Duplicate card
  copies it) gets an id of its own before Memora gives it a colour, so the
  colour stays on that card.
- Help & shortcuts lists the Alt 1-9 pages in the sidebar's order.

### Verified

- What Memora keeps in a board file survives a save from Obsidian Kanban: the
  plugin parses the whole settings JSON and writes the whole object back, so
  the `memora` key with lane, card and board colours stays, and it keeps a
  card's ` ^blockid` at the end of the card's first line. A round-trip test
  covers a save and a card dragged to another lane.

## [3.1.0] - 2026-11-24

Kanban boards that people and agents work on together, in the Obsidian Kanban
format: on their own page and embedded in notes, with a preview in the Mnemo
chat. Notes and
boards share one page frame that reads well on phones, tablets and desktops,
and the navigation is one system on every screen.

### Added

- Kanban boards. A note whose frontmatter has `kanban-plugin` (the format of
  the Obsidian Kanban plugin) always opens as a board: every `## heading` is a
  lane, every `- [ ]` / `- [x]` item a card. Boards made in Obsidian Kanban
  open as they are. A lane title ending in ` (3)` shows its card limit, a lane
  with the `**Complete**` marker ticks off the cards moved into it, and
  overdue dates are marked. Drag cards and lanes with a mouse or a finger (a
  long press on touch screens), tick off, archive, restore and delete cards,
  and add, rename, move and delete lanes. Keyboard: arrows move between cards,
  Alt+arrows move the card, Enter edits, Space ticks off, Delete archives.
  Light and dark, left to right and right to left.
- A card form for adding and editing a card: its text, a checklist (add,
  tick, reorder with Alt+arrows, remove; the card shows done of all and a thin
  bar), a colour, the lane (a picker of the board's lanes), done, a due date from a small calendar (Today, Tomorrow,
  Next week, No date) with an optional time, linked notes (a search over the
  vault, each a chip) and tags (the vault's tags with their counts, a new one
  last), plus Archive (with Undo) and Delete. A dialog on wider screens and a
  bottom sheet on phones that never runs wider than the screen, its lists
  opening inside it; Enter saves, Esc closes the open list, then the form.
  It is written back into the card's own line exactly as Obsidian Kanban
  writes it: `[[Note]]`, `#tag`, `@{2026-01-31}` and `@@{10:30}`,
  following the board's `date-trigger`, `time-trigger`, `date-format` and
  `time-format` settings. Pieces stay where they were in the text, new ones
  join the end of the first line, and text the form does not know stays as it
  is.
- The folder picker of New note, New board and Move shows the chosen folder
  above the list, marks it clearly (filled, ticked, bold) and opens with it in
  the middle of the list, never under a faded edge.
- Boards managed like folders: a board's ⋯ menu changes its colour and icon,
  duplicates it and puts it into a note (Embed in a note…); a lane's menu
  duplicates it, sets its colour and its card limit (Obsidian's ` (N)`),
  archives or deletes all its cards and deletes it with Undo; a card's menu
  duplicates it, sets its colour and deletes it with Undo. Colours live in the
  board's own settings block (under `memora`, with tag colours in Obsidian's
  `tag-colors`), and a coloured card gets a block id (`^abc123`), so the file
  stays a valid Obsidian Kanban board.
- Board notes in the Notes page: the toolbar keeps History and Ask (the
  reading controls of other notes are not needed), and Edit Markdown source in
  the ⋯ menu opens the raw text; Save or Close go back to the board.
- Several boards in one note: `![[Board name]]` on a line of its own shows
  that board live in the note (drag, tick off and add cards, live updates, an
  Open button), one independent board per embed, each its own Obsidian Kanban
  file. A plain `[[Board name]]` line shows a compact card with the board's
  lanes and progress, and a version from the history shows embeds as cards.
  Add board in the note editor creates a board (in the note's folder unless
  another is picked) or picks an existing one (Existing board…) and embeds it
  at the cursor, and Embed a board… in a note's ⋯ menu adds one at its end; Turn into board in a note's
  ⋯ menu makes a list note a board (headings become lanes, list items cards,
  after a check that shows what you get; the earlier version stays in the
  note's history).
- Where a board shows up: the foot of a board's page has one Mentioned in list
  of every note that mentions it, those that show it (`![[...]]`) first, each
  with a small marker (a board icon, "Shows this board", or a link icon,
  "Links here"), and Links to only when its cards link out; its preview in
  the Mnemo chat folds out the same list as "In 3 notes"; in Mnemo's replies a note that embeds boards
  carries a small board badge, and its card folds out a list of those boards
  with their progress. Agents see the same: `kanban_list_boards` and
  `kanban_get_board` return `embedded_in` and `linked_from`, and a note read
  (`read_memory`, `/api/note`) returns the `boards` it embeds. All of it comes
  from the note cache, so nothing is scanned per view.
- A Boards page (`/boards`, in the sidebar next to Notes): every board as a
  card with its folder, lanes, progress and last change, a filter and live
  updates. New board sits wherever New note does: the sidebar, Overview and
  the folder view header (one New button: Note or Board, a menu by the button
  or a bottom sheet on phones), its empty states and add row, folder and
  note menus, folder cards in the brain, search, and the `B` key next to `N`;
  a missing `[[link]]` offers Create as a board too. It creates the lanes To
  do, Doing and Done in the interface language, the last one marked Complete,
  and opens the board. Board notes carry a board icon in
  the folder tree, note lists, pins and search (`board: true` on `/api/tree`
  entries).
- Boards in the Mnemo chat: a board mentioned in a question, linked in a
  reply, handed over by Mnemo or used by a kanban tool shows under the reply
  as a board preview: its name, folder, how many cards are done, its lanes as
  bars and the first cards of each lane, kept up to date as agents change the
  board. A tap opens the board. Everything a reply hands over (notes, boards,
  pictures) stacks in one column as wide as the reply. In Mnemo's replies boards and notes look different:
  links, chips and cards of a board carry the board icon and a violet accent,
  and a note card shows a line of the note.
- Kanban tools for agents and Mnemo, everything a person can do on a board, in
  four permission groups (each a switch for Mnemo, its sub-agents and every
  API key, following scopes, privacy rules, note locks, and Ask first, Auto
  and Read only): Boards: read (`kanban_list_boards`, `kanban_get_board`, with
  colours, checklists and card fields), Boards: cards and lanes
  (`kanban_add_card`, `kanban_move_card`, `kanban_update_card` with linked
  notes, tags, date, time, checklist and colour, `kanban_card` to duplicate,
  delete or restore, `kanban_lane` to add, rename, move, duplicate, colour,
  limit, archive, clear or delete), Boards: create and manage (`kanban_board`
  to create, turn a note into a board, rename, move, duplicate, delete, colour
  and icon, tag colours and Obsidian Kanban settings such as `date-colors`)
  and Boards in notes (`kanban_embed` to put a board into a note or take it
  out). 86 tools in all. Their descriptions tell agents how to put several
  boards in one note: one board note per board, each embedded.
- `GET /api/kanban`, `GET /api/kanban/boards` and `POST /api/kanban` for the
  web app, and a Kanban boards page in the Docs.

### Changed

- Reading settings (Aa), rebuilt: a popover on wider screens and a bottom
  sheet on phones with a live preview, sixteen page colours and an accent,
  nine fonts, size, line and paragraph spacing, alignment, hyphenation, width,
  pictures, headings, link colour and underline and code theme, each for every
  note or for this note only, with Reset per section. On a board, Aa opens
  Board view: spacing, lane width, card style, background, whether done cards,
  empty lanes, dates, tags and links show, and colouring cards by their own
  colour, their tag or their due date.
- One page frame for every note view (a note, a board, a version from the
  history, the editor): the same gutters, paper padding, title size and place
  per screen size (phone up to 760px, tablet up to 1099px, desktop), so moving
  between a note and a board never shifts the page. Notes read in one column
  whose width follows the text size (about 70 characters a line) with a calm
  meta row (folder, last change, words). A board runs the full width, its
  first lane in line with the title and its scroll area reaching the edge.
- The foot of a note is one component everywhere: Mentioned in and Links to,
  each with a count, the same chips for a note, a board and a link not
  created yet, wrapping on phones, folding away (remembered) and showing a
  long list in part.
- One board in two sizes (its own page, embedded in a note):
  lanes scroll sideways on their own, with no scrollbars: an edge fades on a
  side only while there is more that way (left and right for the lanes, top
  and bottom inside a tall lane, never while a card is dragged), snap one lane at
  a time on narrow screens with dots to jump between lanes, keep their header
  in view and say so when they are empty. On cards, `[[links]]`, `#tags`,
  `@mentions`, dates and `- [ ]` steps show as chips and boxes, cut cleanly
  when long.
- Navigation, one system everywhere: the sidebar groups its pages into
  Workspace (Overview, Notes, Boards, Tags, Brain) and Agents (Mnemo, Activity,
  Agents), with Trash and Settings in its footer; each group folds like an
  accordion (remembered) and the Library heading sticks to the top while you
  scroll. The menu under your name keeps your account, appearance, system
  pages (Tools, Access rules), help and sign out. On phones the bottom bar
  keeps Overview, Notes, Brain, Activity and More (every other page, Boards
  included, in the same groups), slides away while the keyboard is open (so it
  never covers the field you type in) and while the toolbar is hidden (F, now
  also on boards and in the editor; Esc or F brings it back), and the side menu opens at the full
  width of the screen; bottom sheets sit above the keyboard. Alt+1…9 follow the sidebar's order.
- Saving a board rewrites only the lines of the cards and lanes that changed:
  the `%% kanban:settings %%` block, the archive, unknown settings and any
  other text keep every byte, so the board still opens the same in Obsidian.
  Every change is a normal save of the note: one commit in its version history
  (`kanban: move card to Doing in Work/Board.md`), an entry in Activity and a
  live update on every open board. Edits carry the board's version, so a board
  changed meanwhile is never overwritten: the web board applies the edit again
  on the newest version, and an agent is told to read the board again.

## [3.0.1] - 2026-11-24

Mnemo steers its sub-agents, its plan belongs to the chat, and the chat fits
every screen better.

### Added

- Mnemo manages its sub-agents with a new `agents` tool: list them, set one up
  ahead of its task, change its instructions, model or name, send a running
  one a message, wait for it, stop it, mark it done or remove it from the list.
  A running sub-agent takes a new model or instructions from its next step.
  Every sub-agent has a short id that never changes (a1, a2, …), shown on its
  card: Mnemo points at it by id, so a name can change freely, and stop, done
  and remove take several at once (or all). Sub-agents a chat ran before this
  update are on the list too.
- Sub-agents in the background: `delegate` with `wait: false` lets a sub-agent
  work while Mnemo goes on; Mnemo collects its answer with `agents` wait, and
  the reply never ends before every one has answered.
- Every sub-agent card shows Instruction, Activity and Answer from the start,
  whatever it is doing; Activity opens while it works and stays folded if you
  fold it.
- Clear the plan: a button on the plan puts away a plan you no longer want
  (while no reply runs).
- Resizable panes on desktop: drag the edge of the chat list or of the side
  panel (Agents, In this chat) to change its width, like the page preview;
  each keeps a minimum so nothing gets squashed, a double-click resets it, and
  the width is remembered on the device.

### Changed

- Mnemo's plan belongs to the chat, not to one reply. Mnemo adds, edits,
  checks and removes single steps as it works, every device sees each change
  live, a stopped reply leaves the plan as it was (Mnemo sees it again next
  turn), and it closes the moment every step is done.
- Long chats open and scroll lightly: only the latest questions go on the page
  at first; earlier ones come in as you scroll up (or with Show earlier
  questions), jump to one on the timeline, or open a search hit there.
- Pictures for a model that cannot see: only the pictures in your newest
  message go to the image model (earlier ones never hold up another question),
  and you hear of it in a short toast instead of a line in the chat.
- The chat list is roomier: wider rows with the time and a preview, the ⋯ menu
  always in reach (larger on touch screens), a drawer on tablets and a whole
  screen on phones, with a bottom bar for the rest.
- Mnemo's questions read more easily: the question sits on its own band (who
  asks, then the question in larger type), the answers below as separate rows
  to tap, and Mnemo gives as many options as the question needs.
- The model picker sits on its own solid surface above the chat, as a pill in
  the top row, and the chat fades out before it passes under it.
- In dark mode the What's new header is a light band, so it stands out from
  the dialog.
- A fleeting chat on a phone fills the screen, with a compact header and the
  message box pinned above the keyboard.

### Fixed

- Messages and the message box now share exactly the same edges in compact,
  wide and full width, with or without the timeline rail.
- Compact, wide and full width follow the chat's own width, so they keep
  their look when the side panes are dragged; a squeezed chat gets the narrow
  layout.
- Tool steps in a narrow chat take two lines instead of overlapping their
  result, and Mnemo's sub-agent steps say what they did ("Marked 3 sub-agents
  done").
- Scroll to bottom no longer shows when the chat is already at its end; it
  checks again on resize, the keyboard, new content and loaded pictures, and
  shows only when you are about half a screen away.
- Stop always lets the next queued message go out, also when the reply was
  waiting for your answer.
- Tapping an option of Mnemo's question (or any button in the chat) while
  typing no longer misses: the message box folds after the click, not on the
  press, so nothing slides away under the pointer.

## [3.0.0] - 2026-11-23

Memora speaks your language, Mnemo shows its plan as it works, and you decide
what it may use and see.

### Added

- Languages: the whole interface in many languages, right to left included.
  Pick one from a grid in Settings, Appearance, Language, per device; Auto
  follows the browser. The welcome tour and the terminal setup ask for it
  first, and the server keeps a default language for new devices (English
  until you pick one). Dates follow the language, and each language loads on
  its own, so the app stays light.
- Mnemo's plan: for a longer task Mnemo lists its steps (`update_plan`) as a
  checklist on the message box, each one not started, in progress or done,
  live. Without a plan, the checklist follows the reply's sub-agents. A
  finished plan folds away by itself.
- Tell Mnemo about you: a new chat offers, once, a few words about you
  (optional), or "Describe me from my notes", where Mnemo reads your vault and
  keeps what it learns; or skip it.
- Tools per agent: switch any tool off for Mnemo itself or for its
  sub-agents (Settings, Mnemo, What Mnemo can use), Mnemo's own tools included
  (pictures, chats, plans, sub-agents).
- Private from Mnemo: Mnemo is listed with the agents in a note's, folder's or
  picture's privacy panel, so anything can be kept out of its sight and its
  sub-agents', its history included. A private picture stays unseen to
  `view_image` too.
- `/mnemo#fleeting-chat` opens a new fleeting chat straight away.
- A Mnemo page in the docs: what it does, its tools, sub-agents, permissions,
  privacy and settings.
- Share Memora: once after this update, a small card (a corner card on
  desktop, a sheet on phones, with a short timer and a close button) invites
  you to share Memora or star it on GitHub. Open it again any time from the
  account menu.

### Changed

- The welcome tour is rebuilt: layered scenes for each step, a segmented
  progress bar, Mnemo introduced as the one that keeps your notes tidy while
  your other agents read and write them, and the language and server name
  asked at the start. The terminal setup asks the same two first.
- One chat layout on every screen. The model sits above the chat as a plain
  name with a chevron; its list marks the default model with a pin and a
  Default badge, and any model's pin makes it the default. Agents, Think and
  the context meter sit under the message box on the right; Agents is always
  there.
- The live status, the plan and the queue share one tray on top of the
  message box. Each part opens and folds smoothly and the chat above shrinks
  with it, so nothing covers the conversation.
- A fleeting chat is a dark, rounded room inside the normal page, in Mnemo's
  teal, with a calmer welcome and a way back to a normal chat before the first
  message.
- The note under the message box is smaller, wraps instead of being cut, shows
  on every screen and goes once the chat starts.
- What Mnemo knows about you is one plain list: no kinds to pick, and several
  lines add several notes at once. "Describe me from my notes" is there too.
- New chat suggestions are written in the language you picked for the screen,
  not the language of your notes.
- Settings, Mnemo: Add model opens a dialog from the Models header, and
  fallback models have their own card with Add in its header.
- All images in Settings: every picture is the same square card, its name on
  a soft fade at the bottom, with where it is used and Delete on hover.
- The sub-agent line in a reply spans the reply, with a clear View button.
- Agents panel: the newest sub-agent on top in every section; its activity
  shows the latest step first in a short window that fades out, with Show all
  to open it fully and fold it back.
- The scroll button reads "Scroll to" with an arrow down.

### Fixed

- A plan stayed on screen after starting a new chat.
- The Think button showed only after the first message.
- Stop did not show for a reply started elsewhere (another device or the
  queue); any running reply now shows it.
- Coming back to the window puts the cursor in the message box again.
- A click in the padding of the message box closed and reopened it.
- The folded Settings menu cut its icons off.
- A fleeting chat showed "Connect a model first" once the models had loaded,
  even with models set up.
- Fleeting chats offer the same suggestions, skills and Fresh ideas as any new
  chat, and Mnemo knows every tool and sub-agents work there too; only its
  notes about you stay out.
- The live status line shows the arrow only when a click opens something (the
  sub-agents, or the reply's steps); otherwise it is plain text.
- A tool switched off in What Mnemo can use stays off on every path, sub-agents
  and questions to you included.

## [2.2.1] - 2026-11-22

### Changed

- The live status (what Mnemo is doing and for how long, or how many
  sub-agents are working) is one line above the message box, outside the
  reply, shown only while Mnemo works. Click it to open the Agents panel while
  sub-agents run.
- Steps in the Agents panel take two lines, what they did and how it went, so
  a long title no longer runs into its result.

- Sub-agents need no setup: the named sub-agents in Settings are gone (typing a
  name there redrew the whole page). Mnemo names each sub-agent as it starts
  it; the settings keep only "Ask before sub-agents run".

### Fixed

- Mnemo saw only the first 40 models for sub-agents, so a model such as the
  default one could be missing from its list. It now gets every model, with
  the default and fallback models named, and a model asked for by its short
  name (the model id without its provider) or label is found; a name that is not a
  model here is refused instead of running on another model.
- Saying yes to sub-agents and then writing again ("where are they?") made
  Mnemo ask again. The yes now holds until the sub-agents ran on it.

## [2.2.0] - 2026-11-22

Mnemo gets a model for each job, sub-agents, its own notes about you, and a
rebuilt chat list.

### Added

- Models for each job (Settings, Mnemo): one that reads images
  (`describe_image`; it also describes attached pictures for a chat model that
  cannot see), one that makes images (`generate_image`, shown in the chat and
  kept in a note on request), one that reads replies aloud (Listen under a
  reply, with a voice) and one that listens (the mic in the composer). The mic
  and Listen show only once their model is set. Images, speech and
  transcription use OpenAI-compatible providers.
- Sub-agents: other model runs with a name and a job, or a general helper with
  no set up. Mnemo hands each a self-contained task with `delegate`, several at
  the same time, and answers from what they report. A sub-agent picks its model
  the way a chat does (the one you asked for, else its own, else the default
  model, then the fallbacks), can ask Mnemo a question (`ask_mnemo`), takes
  follow-ups, and summarises its own work when its context fills up. Switch a
  sub-agent's model from the Agents panel, like the chat's own.
- The Agents panel (header, top right): every sub-agent of the chat, live, like
  the chat itself: running (its tools, its text, its tokens and context),
  idle, done. A reply shows only one line ("3 sub-agents · 2 working · 1 done").
- A live status while Mnemo works: what it is doing and for how long
  (thinking, a tool, a retry, a fallback, compacting, sub-agents at work).
- Permission modes: Ask first (asks before changing notes and before running
  sub-agents, with a rough token estimate), Auto (changes and sub-agents go
  ahead without asking) and Read only (Mnemo reads and answers, never changes
  notes).
- What Mnemo knows about you: short notes Mnemo keeps by itself on how you like
  answers, who you are and what you like (`remember_owner`,
  `update_owner_memory`, `forget_owner_memory`). Not a system prompt: each
  message carries them when they changed. See, add, edit and delete them in
  Settings, or turn learning off. Nothing is learned in a fleeting chat.
- Storage health: notes, images and chats are each measured against their own
  room (a limit you set in Settings, or the free disk space). At 90% a banner
  says it is almost full and at 99% full, with a way to tidy up; MCP tool
  results then carry a `storage` notice, so any agent knows and tells you.
- A gallery of every image in Settings: where each is used, its folder, size
  and link, the ones nothing uses, and the pictures sent in Mnemo chats.
- Archive chats, and All chats at `/mnemo/chats` with Pinned, Chats and
  Archived.
- Chat width in Appearance: Compact, Wide or Full, per device.

### Changed

- The chat list is rebuilt: actions sit on an icon rail (new chat, search, all
  chats, Activity, Appearance, Settings, Memora) that stays on desktop when the
  list is hidden; pinned chats have a list of their own; every chat shows an
  icon for its kind (chat, note, folder), its title and time and a line of its
  last message, under Today, Yesterday, Previous 7 days, Previous 30 days, then
  months. All, Chats and Notes filter the list.
- Send now and Stop take over at once: the reply ends where it is (its text
  stays) and the next message starts right away, whatever the reply was doing.
  Send now in the queue has its own icon.
- Fleeting chats look anonymous and quiet in any theme.
- What's new picks the release from a dropdown, with a new footer.
- The timeline rail keeps a fixed height with a knob for where you are.
- A chat sends the model only its newest 3 pictures (older ones by name).
- The line under the prompt about notes, Activity and History shows on a new
  chat only.

### Fixed

- A message sent with Send now could wait until the cut reply's model call
  ended, or stay queued for good after a compaction.
- A model behind a router that cannot take pictures (it times out or fails
  without saying why) no longer stalls a chat for minutes: the request goes
  again at once with the pictures described by the image model, or by name,
  that model is remembered, and the chat says so with a button to set a model
  that reads images.
- A chat no longer switches back to an old model because a page open since
  before the change still had it picked.
- Restarting or updating the server while Mnemo answers keeps what it wrote,
  with Try again, and the server stops at once instead of hanging for a minute
  and a half.
- Pictures in a chat no longer turn into "not found"; a removed queued message
  takes its pictures with it.
- A reply cut while a tool ran left a tool call without its result, which some
  providers refuse.
- On phones the timeline rail answers a press and hold at once; the model
  divider is centred; the Rename field for a chat is styled.

## [2.1.12] - 2026-11-18

### Changed

- What's new picks the release from a dropdown (newest first, the latest
  selected) instead of a sliding row of versions.
- A fleeting chat looks like a private room: dark in either theme, an
  incognito mark, and what is and is not kept spelled out.
- The line under the prompt about notes, Activity and History shows on a new
  chat only.

### Fixed

- On phones the timeline rail answers a press and hold at once (a wider strip
  to land on, no swipe needed first, no long-press menu).
- The divider that marks a change of model sits centred in the chat column
  instead of hugging the left edge.

## [2.1.11] - 2026-11-18

### Changed

- The Think chip shows for every model that is not an old Claude model,
  router aliases included, so the thinking level can be set even when the
  model's name says nothing. It hides once the provider refuses both the
  effort and the thinking fields.

## [2.1.10] - 2026-11-18

Each chat keeps its own model, and a model change is always marked.

### Changed

- A chat keeps the model it began with or was switched to (stored with the
  chat); the default model only applies to new chats. When a chat's model is
  gone or cannot answer, it takes the default, then the fallback models, then
  the first pinned model.
- When a fallback model takes over, the chat switches to it, says so, and a
  divider marks every change of model in the conversation (also inside a
  reply), so it is clear which model wrote what.
- A model that is out of quota, has its key refused or is not found goes
  straight to the next fallback model; a provider that is only busy gets one
  quick retry when a fallback is lined up. The reason shows in a few words.
- The model picker and the memory ring sit under the prompt, on the right;
  the prompt keeps the thinking level and Send.
- The fleeting button shows only on a new chat (and in a fleeting chat, to
  leave it).

### Fixed

- The thinking level was missing for models whose name gives nothing away
  (router aliases): a model that has shown its thinking is now offered it,
  and OpenAI-style routers get `reasoning_effort`.

## [2.1.9] - 2026-11-18

Chats stay in step on every device, and the queue never gets stuck.

### Added

- Live chats on every device: a message sent from one device shows on every
  other device that has the chat open, and Mnemo's reply streams on all of
  them (`GET /api/assistant/sessions/{id}/watch`).
- Fallback models (Settings, Mnemo): up to five models, in order. When a
  reply's model fails after its retries, the next one carries on by itself;
  with none left the error stands and the owner tries again by hand
  (`@mnemo` requests keep their own retries).
- Thinking level next to the model, for models that can think: Auto, Off,
  Low, Medium or High (Anthropic `output_config.effort`, OpenAI
  `reasoning.effort` / `reasoning_effort`, OpenRouter-style `reasoning.effort`).
- Switching the model of a chat that has begun asks first.

### Changed

- The queue lives on the server, shared by every device: queued messages go
  out one by one as each reply ends, whether it finished, was stopped or was
  cut. A failed reply pauses the queue until a message is sent now or the
  queue resumes. Send now, Clear and Resume are always available
  (`/api/assistant/sessions/{id}/queue`).
- Send now (a queued message, or Ctrl/Cmd+Enter) no longer slips the message
  into the running reply: the reply is cut where it is and the message is
  answered as a new turn of its own (`/steer`).
- Stop keeps what the reply wrote so far in the chat (`meta.stopped`).
- A long queue shows three rows with a fade and scrolls; Show all opens it.

### Fixed

- The compaction summary shows as it is written and can always be opened,
  instead of an empty divider until the chat was opened again.
- After Stop, queued messages could lose their buttons and never go out.

## [2.1.8] - 2026-11-17

`@mnemo` requests are never dropped.

### Fixed

- An `@mnemo:` request Mnemo could not answer (the AI provider or the
  network down, or no model yet) is no longer struck through with "Could
  not answer": it stays open in the note and is tried again after 1, 3, 10
  and 30 minutes, then hourly (up to about a day; any change to the note
  starts over). A retry runs the same message in the note's chat instead of
  asking twice, and only the answer to that request is written back.
- What's new: the release row starts flush left and fades only on a side
  with more to scroll to; an arrow shows only where there is somewhere to go.
- Opening Mnemo at `/mnemo/<id>` shows that chat's title right away instead
  of "New chat" while it loads.
- Fresh ideas shows a shimmer on the button and placeholder cards while
  Mnemo writes, instead of a spinning icon.

## [2.1.7] - 2026-11-17

Skills, fleeting chats, suggestions that change, and a note's chats that
follow the note.

### Added

- Skills: notes in the vault's `Skills` folder (file name = skill name, a
  `description:` line, then the steps). Typing `/` in Mnemo's message box
  lists them; `/name ...` sends the skill's steps with the message
  (`meta.skill`). Mnemo makes, changes and removes skills with its note
  tools. New endpoint `GET /api/assistant/skills`.
- Fleeting chats (the eye in Mnemo's header): not kept, left out of the chat
  list, search and Mnemo's look-back tools, and deleted with the pictures
  sent in them when the owner leaves (or after 30 minutes idle). Changes to
  notes stay. `POST /api/assistant/sessions` takes `fleeting: true`.
- Suggestions on a new chat change each time: the owner's own (Your
  suggestions, kept), ones Mnemo writes from recent notes (refreshed at most
  every 12 hours, or now with Fresh ideas) and built-in ones; skills show as
  chips. Endpoints `GET/POST /api/assistant/suggestions` and
  `POST /api/assistant/suggestions/refresh`.
- Mnemo tool `view_image`: look at a picture in the vault (a note's
  picture by its path); a web address is refused with a note to send or add
  the picture instead.
- Ask Mnemo from a note's page offers that note's earlier chats
  (`GET /api/assistant/sessions?about=<path>`).

### Changed

- All `@mnemo:` requests in one note go to that note's one chat (titled
  `@mnemo · <note>`), and a note's chats follow it when it is renamed,
  moved, sent to the Trash or restored.
- An `@mnemo:` request Mnemo writes into a note from a chat or the console
  is answered like the owner's; what it writes while answering a request
  never asks again.
- Deleting chats also deletes the pictures sent in them (pictures placed in
  notes stay in the vault).
- What's new: arrows show only where there is more, and a new footer with
  the GitHub star count.
- A page open beside the chat folds the chat list and "In this chat" away
  so the chat keeps its room; the list comes back when the divider leaves
  room for it, and everything returns when the page closes. When the chat
  and the page cannot both fit, the page opens full screen.

### Fixed

- Pictures in notes are capped at about 60% of the screen height (480 px).
- Leaving a chat while Mnemo answers no longer shows a network error; the
  chat reconnects to the running reply.
- Chats left with their question's first words as the title (the model
  could not name them) get a proper title on the next reply; titles have
  room for models that think first.

## [2.1.6] - 2026-11-17

Mnemo's pages become versions of one file, chats can be cleaned up in bulk,
and a chat is compacted only once it is full.

### Added

- Page versions: an HTML or SVG page Mnemo rewrites under the same title is
  the next version of the same file. Cards show v1, v2 and latest (older
  ones dimmed), the preview panel steps between versions, and the newest
  opens beside the chat by itself on a wide screen (or replaces what an open
  panel shows). Mnemo is told to rework its latest version when asked to
  change or tidy a page, and to start a new page only when asked.
- A draggable divider between the chat and an open page (keyboard arrows
  too; double-click resets). The page keeps at least 360 px, the chat at
  least 420 px, and the page at most 75% of the width; the width is
  remembered per device.
- Deleting many chats: Select chats (pick several, then Delete), Clean up
  chats (untouched for 7, 30 or 90 days) and Delete all chats, from the ⋯
  beside New chat and the chat menu. Pinned chats are kept unless asked; a
  chat answering right now is left alone. New endpoint
  `POST /api/assistant/sessions/prune` (`ids`, `older_than_days` or `all`,
  with `keep_pinned`).
- Mnemo tool `list_chats` (the owner's chats, newest first, optionally by
  title) and paging for `read_chat`, so Mnemo can connect a chat with
  earlier ones.
- Mnemo tools `list_artifacts` and `read_artifact`: the pages Mnemo wrote,
  across chats, and a page's full source by version, so a page can be
  reworked or reused from another chat. Pages live in their chat's messages
  and are deleted with it; the "In this chat" panel lists them under Pages.

### Changed

- Auto-compaction starts only when a chat's history fills all the tokens it
  may use (the model's context minus the room kept for the reply), instead
  of at 80%. While it runs, a working divider with a clock shows in the
  chat; it turns into Compacted (with how long it took) and the reply goes
  on. Compact now shows the same divider.
- Page cards are as wide as the reply, tinted with an accent edge and an
  accent Open button, and long titles end in an ellipsis.
- Mnemo's chat list foot: Appearance is one wide button (showing the theme
  and background in use) above Activity, Settings and Memora.
- Thin rounded scrollbars in the chat, the message box and the chat list
  that show only while scrolling; the track keeps its width, so nothing
  shifts.
- What's new: releases slide in one row with arrows (newest first) and the
  footer stacks neatly on phones.

### Fixed

- The New chat button in Mnemo's chat list header on phones no longer takes
  the unread badge's look.

## [2.1.5] - 2026-11-17

Unread chats agree on every device, Mnemo's chat list ends in one tidy row,
and phones no longer send a message on Enter.

### Changed

- Unread chats are remembered on the server instead of per browser: a chat
  read on one device is read on all of them. New endpoint
  `POST /api/assistant/sessions/{id}/seen`; the chat list carries each
  chat's `seen` count. The first list after updating counts everything
  there as read.
- The scroll-down button in Mnemo's chat is a plain scroll to the bottom;
  the "New messages" label is gone (it also showed for older messages).
- On touch keyboards Enter adds a new line in Mnemo's message box and the
  send button sends; on physical keyboards Enter still sends and
  Shift+Enter adds a line.
- Mnemo's chat list: theme, chat background and text size moved into an
  Appearance panel (a bottom sheet on phones), and the foot of the list is
  one row of four tiles: Appearance, Activity, Settings and Memora.

## [2.1.4] - 2026-11-17

Mnemo's pages open like files, a button takes you back to the latest
message, and chats with news are marked.

### Added

- A scroll-down button in Mnemo's chat: it appears in the middle above the
  message box when the latest message is out of sight, and turns into "New
  messages" when a reply arrives while you are reading further up.
- Unread chats: the sidebar's Mnemo item (and its menu entry) shows how many
  chats have news you have not seen, and the Mnemo chat list marks each one
  with its number of new messages, in bold. Kept per device; a chat counts
  as read once it is open on screen.

### Changed

- An HTML or SVG answer now shows in the chat as a file card (title, kind
  and length, Open and Download). Opening it shows the page in a panel
  beside the chat on a wide screen, with the chat making room, and full
  screen on tablets and phones; the panel has Preview and Code, Copy,
  Download and a clear Close (Esc). A page Mnemo has just written opens
  beside the chat by itself when there is room.

### Fixed

- The "Compacted" divider sits in the middle of the chat column again (its
  own margin overrode the column's centring).

## [2.1.3] - 2026-11-17

Mnemo can answer with a picture: charts, diagrams and small pages show as a
live preview right in the chat.

### Added

- HTML and SVG answers: when a chart, graph, diagram, timeline or mock-up
  explains better than text, Mnemo writes one self-contained page and, once
  the reply is done, the chat shows it as a live preview (the eye) with Code,
  Copy, Download and Full screen. The page runs in a sandboxed frame with no
  access to your notes, your session or the network beyond scripts and
  styles from https, so it costs the server nothing. Older chats learn it
  too.

### Changed

- The divider where a chat's memory was compacted now just says
  "Compacted", centred between its lines on every screen size; open it to
  read the summary.

## [2.1.2] - 2026-11-16

Mnemo fits your screen and rides out a provider that is down for a moment:
full width on phones, a text size you choose, and plain errors with Try again.

### Added

- Text size for Mnemo's chat: Auto, Small, Medium or Large, from Appearance
  in the chat list or Settings, Mnemo (kept per device). Auto is small on
  phones, so more fits on the screen, and medium elsewhere. Replies, your
  messages, questions, steps and thinking all follow it.

### Changed

- On phones Mnemo's replies drop the avatar beside them and use the full
  width, with equal margins on both sides; the timeline narrows into the
  right margin.
- When a reply fails (the provider answers 503, 404, 401, 429, times out…)
  Mnemo says what went wrong in plain words with Try again (and Open
  settings when the key or model needs a look); the provider's full error
  shows only when you open it. In the console `/details` prints it.
- A provider that is briefly down or busy (502, 503, 504, 429, a dropped
  connection) is asked again up to three times over about half a minute,
  with a note in the reply, before Mnemo shows an error; never once text has
  started to stream. An HTML error page from a proxy is cut down to its
  title in the error.

## [2.1.1] - 2026-11-16

Mnemo asks before it guesses, works on its own when you let it, and takes
messages while it works.

### Added

- Mnemo can ask you a question with options listed one under another, and
  Other, which opens a box in the card for your own answer; its reply ends
  there and your answer goes on. Sending something else instead marks the
  question skipped. In the console the options are a pick list.
- Permission: **Ask first** (the default: Mnemo reads freely, but a change to
  your notes waits until you approve it through one of its questions) or
  **Auto** (changes go ahead without asking and long jobs keep going, up to 40
  steps a reply). Switch it from the chip in the composer, Settings, Mnemo,
  or `/auto` and `/ask` in the console. Requests written with `@mnemo:` in a
  note count as approved.
- A queue: what you send while Mnemo is answering waits above the prompt,
  can be reordered (arrows or drag) or removed, and goes out by itself when
  the reply ends (not after Stop). Ctrl/Cmd+Enter, or the Enter button on a
  queued message, steers the running reply instead: Mnemo reads it before its next
  step, and it shows inside the reply. While a reply runs the button is Stop,
  and turns back into Send (to the queue) as soon as you type.

### Changed

- On the Mnemo page notices appear at the top right, clear of Send and Stop.
- The composer reads left to right: attach, the permission chip, then the
  model (with its pin) beside the memory ring and Send.
- Mnemo's replies sit on a frosted card that stays readable over any chat
  background; the chat scrolls without a scrollbar (the timeline and the
  edge fades show where you are).
- Thinking, steps and every other detail start closed; an open section keeps
  its header in view while you scroll through it, so it closes from anywhere.
- A reply without approval runs up to 25 steps before it pauses (was 10).

### Fixed

- Mnemo no longer shows as "key removed" in Your AIs, nor greyed out in Live
  activity: it is built in. Your AIs lists five agents, with Show all for
  the rest.
- The note panel's Contents and Details tabs, and Outline, Links, Mentions
  and Images, follow the reading theme, so they stay readable in every
  theme; the four tabs always fit, each count above its name.
- A long note path no longer runs over the step's title and result.
- The ⋯ on each chat in the list works on touch screens (iOS spent the first
  tap on a hover), and All chats opens a folded chat list.

## [2.1.0] - 2026-11-16

Mnemo, a notes agent built into Memora, and images that live beside their
notes. The state database needs no migration: Mnemo keeps its chats, models
and sealed API keys in a separate `assistant.sqlite3` beside it, so 2.0 can
still roll back by swapping the binary.

### Added

- **Mnemo**, the notes agent built into Memora. Add as many providers as
  you like, each with its own name and ID: OpenAI (Chat Completions or the
  Responses API), Anthropic (Messages) or any OpenAI-compatible server
  (OpenRouter, Groq, Ollama, LM Studio, vLLM…), with your own API key; the
  key is sealed on the server and never sent back. Each provider can be
  tested, switched off (its models leave the pickers) or deleted.
  Mnemo finds, reads, writes, tags, links, moves and tidies notes with
  Memora's own tools, under its own name in Activity. It has no web, shell,
  admin or delete-for-good tools.
  - A full-screen chat page at `/mnemo` (no app header or tab bar; close it
    with the X or Esc, or go back to Memora from the chat list) with a chat
    list (search, pin, rename, delete). Opening Mnemo (the menu, the floating
    button on every page, Ctrl/Cmd+J or "Ask Mnemo" on notes and folders)
    always starts a new chat, with the open note or folder ready to attach;
    earlier chats are in the list. Drag the button to either side; drop it on the X (or
    use its × on hover) to hide it on that device, and bring it back from
    More, Show the Mnemo button.
  - Thinking as the model writes it: Claude's and OpenAI's reasoning
    summaries, the raw reasoning that OpenAI-compatible servers send
    (`reasoning_content`, `reasoning`, `reasoning_details`; Mnemo asks for it
    and stops asking a server that refuses), and the `<think>` blocks open
    models such as DeepSeek-R1, Qwen and Hermes write into their answers.
  - Mnemo knows the time where you are (its `current_time` tool uses your
    device's time zone) and Memora's own documentation (`search_docs`,
    `read_docs`): it answers questions about Memora and links the Docs page
    it used.
  - Streaming replies with live thinking (where the provider shows it) and an
    Activity block per reply: each step as it happens, then what Mnemo did,
    how long it took and the notes it read or changed (tap to open).
    Wikilinks open notes. The composer rests as a one-line capsule and opens
    on focus with +, the model picker (pinned first, hidden left out), a pin
    that makes the model the default for new chats (browser and console) and
    the memory ring. A timeline rail at the right edge, in thumb reach, has a
    bar per question: tap one to jump, hover it, or press and slide along the
    rail to scrub through the chat (the bars swell under the finger, a label
    names the question, phones tick). The transcript fades under its edges
    while you scroll.
  - Each chat keeps its whole conversation for its model. Near full, Mnemo
    folds the older messages into a summary written by the same model and
    carries on (a marker in the chat opens the summary); the memory ring
    shows how full the chat is, where compaction starts, and compacts on
    request.
  - Attach notes, folders and images to a message with + (or paste and drop
    images): they show as chips above the prompt, each with an ×, in one row
    that slides left and right (arrows on wide screens, no scrollbar). Up to
    four images per message; tap one to preview it. Images go to the model
    as real image input (OpenAI, Responses and Anthropic formats), so it can
    see them; a model without vision gets their names and a notice. Mnemo
    can also put an attached image beside the note it belongs to with its
    `place_image` tool. A big folder or the whole vault goes along as a list
    that Mnemo reads one note at a time, in batches, saying how far it got.
  - In the chat, the pictures that came with a message are tiles (tap for
    the full view, with the others of that message) next to its note chips,
    in the order they were attached, in a sliding row. Under every reply a
    Related row lists what it changed, showed and read.
  - Models: fetch them from the provider, with the context window and
    reply limit it reports in its standard model list, or add them by name;
    pin, hide and pick a default (with no default, new chats take the first
    pinned model, the same one everywhere).
  - Settings, Mnemo: providers, models, your own instructions in plain
    words and the floating button. Temperature, limits and tool steps keep
    sensible defaults (and stay adjustable over `POST /api/assistant/prefs`).
  - Ask Mnemo inside a note: a line with `@mnemo: <request>` (the editor
    offers it as you type `@` or `/mn`; also in a quote or a list item, never
    in code) runs a few seconds after the note is saved. Each request gets a
    chat of its own, titled `@mnemo · <note>: <request>` and shown with an
    "@ note" tag, where its steps and thinking stay; then Mnemo strikes the
    request through
    (`~~@mnemo: …~~`) and quotes its reply right under it; a struck request
    never runs again. Agents can ask the same way with
    `mention_agent` and agent `mnemo`.
  - Every chat has its own address (`/mnemo/<id>`): a reload, a link or Back
    opens the same chat. A new chat is called "New chat" until Mnemo's first
    reply, then the model names it in a few words in your language (a chat
    you renamed keeps your name).
  - The Mnemo sidebar has an Appearance card: the theme switch (light, dark,
    system) and the chat background, picked from preview tiles: Glow (the
    default), Aurora, Mesh, Dusk, Dawn, Deep, Dots, Grid, Lines, Waves, Grain
    or Plain. Quiet and theme-aware (a touch stronger on dark), remembered
    per device.
  - "In this chat", a panel on the right (a drawer on smaller screens):
    every note, folder, image and the vault the chat attached, read, changed
    or showed, grouped, each opening on a tap. The chat list folds away on
    wide screens too; both are remembered.
  - Phones: the Mnemo page follows the part of the screen the keyboard
    leaves, so the composer stays right above it (iOS, Android and the
    installed app).
  - Replies keep going on the server when you leave: open another chat,
    leave the page or lose the network, and the reply goes on; its chat
    spins in the list, and opening it shows the reply still streaming (or
    done). Only Stop ends a reply early.
  - Regenerate under every reply, and Try again on every message of yours
    and on errors: the turn runs again with the chat's model (later turns
    are replaced, after you confirm).
  - Mnemo hands things over: with its `show_items` tool, notes, folders,
    images or the whole vault appear as cards in its reply that open on a
    tap. The model picker links straight to Settings (Manage models and
    providers).
  - Export a chat: Download as Markdown, or Save as a note (in "Mnemo
    chats"), from the chat's menu; `/export` in the console.
  - Search every chat: the chat list's search box finds words in what you
    and Mnemo said (and in titles), marks them, and opens the chat at the
    message. Mnemo can look back too, with its own `search_chats` and
    `read_chat` tools, when you refer to an earlier conversation.
  - Mnemo has its own activity (Mnemo page, Activity; or its row on the
    Activity page): every tool call, each marked with who it was for and how
    it was asked ("owner · chat", "owner · console",
    `research-bot · @mnemo in Inbox`). Activity events carry this as `for`.
  - The console has it too: `/mnemo` chats with the same Mnemo (same chats,
    models and keys), shows its thinking and a summary of each reply, and
    takes `/attach` (a note or folder) and `/image` (a picture file),
    `/pin` (this model for new chats), `/memory`, `/compact`, `/activity`,
    `/search` and `/retry`, and opening a chat with a reply still running
    streams it;
    `/mnemo setup` adds, tests, switches and deletes providers and manages
    models.
  - Routes under `/api/assistant/` (signed-in browser only; API keys are
    refused). See docs/API.md.
- **Images beside notes.** Upload PNG, JPEG, WebP or GIF from the editor
  (button, paste or drop). An image is stored in the note's own folder and
  shown with `![alt](path:name.png)`; a `path:` to an image in another
  folder is copied beside the note on save, so a note never points across
  folders. URLs still work.
  - Images follow their note: moved with it, soft-deleted to the Trash with
    it, restored with it (to the same or another folder) and deleted for
    good with it. An image another note in the folder still shows is kept.
  - A gallery view of a folder's images (that folder only), and an Images
    tab beside a note (this note or its folder). The viewer shows which
    notes and sections show an image and opens the note at that spot.
  - Settings, Images: the largest upload (0.1 to 50 MB, 5 MB by default)
    and how much notes and images take.
  - MCP tools `upload_image` and `list_images` (77 tools in all), and
    `POST /api/vault/image`, `POST /api/vault/image/delete`,
    `GET /api/vault/images`, `GET /api/vault/storage`,
    `GET|POST /api/settings/media`.
- Reading settings offer nine colours (from paper and sepia to night and
  high contrast), nine fonts (including Literata, Atkinson Hyperlegible,
  Nunito, IBM Plex and OpenDyslexic, served by Memora itself) and nine text
  sizes.
- The sidebar can be dragged wider (up to 440 px) while it is open;
  double-click the edge to reset. Collapsing works as before.
- Version history shows a calm loading animation while it reads.

### Fixed

- Staying signed in while you work: the browser's session cookie used to keep
  the lifetime it got at sign-in, so it was dropped after the idle timeout (3
  hours by default) however active you were, although the server kept the
  session alive. Every request now renews the cookie too (at most every five
  minutes), and an open, visible tab you are using renews it while you read
  or scroll. An idle or hidden tab still signs out after the timeout.
- The Brain, Graph and Canvas toolbar no longer lets the search box, its
  shortcut and the badges overlap or spill out on medium widths. On phones
  the search is a plain "Search" pill, and touch screens no longer show the
  "/" keyboard hint.

### Security

- SQLite updated (bundled with `rusqlite` 0.41 / `libsqlite3-sys` 0.39) for
  RUSTSEC-2026-0459.

## [2.0.1] - 2026-10-24

A calmer reader. Notes read like a clean page whatever the reading settings.

### Changed

- Note text has a new type scale: clearer headings, even list spacing,
  quieter code, quotes and tables, and real check boxes for tasks.
- The side panel beside a note has two tabs, Contents and Details. Contents
  has its own tabs for the outline, links and mentions.
- Reading settings keep the choices that look right on every system: Sans,
  Serif and Mono; Default, Sepia and High contrast. Justified text, the
  Rounded and Legible fonts and the Night, Paper and Mint colours are gone;
  a saved choice moves to the nearest one left.

## [2.0.0] - 2026-10-24

A redesign of every page around one calm look, with new tools where people
spend their time: version history for notes, tag patterns, an Activity summary
and a cleaner way to read. The license changes to the GNU AGPL. The state
database needs no migration: a 1.3 install updates in place and can roll back
by swapping the binary.

### Added

- Version history for every note: browse versions with who made them, preview
  one, compare it with the current text and restore it. Restoring adds a new
  version, so nothing is lost. Over HTTP: `GET /api/history`,
  `GET /api/note-at`, `GET /api/diff` and `POST /api/history/restore`; the MCP
  tool `get_history` now also returns `version` and `total`.
- A Trash page at `/trash`: restoring asks where the note goes (its folder,
  another folder or the top level), and deleting for good asks you to type
  DELETE (DELETE ALL to empty the Trash).
- Tags: pick or tick tags to see their notes at once, preview a note in the
  map's card, merge, rename or remove tags in bulk, and find notes by a
  pattern of tags joined with and, or and not.
- Activity is a summary page (numbers, actions over time, what agents do most,
  problems, most touched notes, agents) with every action on its own
  Timeline tab at `/activity/timeline`. An agent's activity lives on its own
  page at `/agents/<id>/activity`.
- Reading: Contents (outline, links, mentions and details) beside the note,
  and a fold-away toolbar (F) for a clean page.
- Maps: a clean view that hides every control (C), a dot grid switch, note
  titles on the maps, and a first-setup guide while the vault is empty.
- Settings: edit the server name and how long browsers stay signed in
  (`POST /api/settings/server`, admin); the folder switch says what moves
  with each notes folder.
- What's new: the notes of each release, shown once after an update and from
  the profile menu or Settings, Version, with a quiet link to star the project.
- New notes keep their title as the file name, spaces included, and the web
  app shows display titles (front matter title or first heading).
- Refused MCP calls are logged, so Activity and the Overview can show what an
  agent tried and was not allowed to do.

### Changed

- **License: GNU AGPL v3.0 or later** (was MIT). You may use, modify and share
  Memora, including commercially; a modified version that you distribute or
  run as a service must publish its source and keep the attribution in
  `NOTICE` ("Based on Memora by Codrihub Tech"). The name and logo are covered
  by `TRADEMARK.md`. Versions 1.3.8 and earlier stay MIT.
- Every page is redesigned: Overview, Brain, Graph and Canvas, Notes and the
  reader, Tags, Activity, Agents, Trash, Settings, Docs, sign-in, welcome and
  setup, with layouts for tablets and phones and the Geist typeface.
- Deleting a note for good also erases it from the vault's version history,
  so no one, agents included, can read it again. Other notes keep their
  versions; their revision ids change.
- Deleting a note for good over HTTP (`POST /api/delete` without
  `mode: "trash"`) needs an admin key, like MCP `delete_memory` with
  `permanent`. Moving to the Trash is unchanged.
- Notes saved from the web app are committed with the signed-in user as the
  author, so version history can tell people from agents.
- The theme follows the device by default, sign-in and setup included.
- The release check also reads the repository's star count (off with
  `MEMORA_UPDATE_CHECK`, like the release check itself).

### Fixed

- An unused setup or reset code that ran out locked the instance; it now goes
  back to idle, and locks older versions took on expiry are lifted.
- Activity summarised only the newest 800 events whatever range was chosen.
- The update offer appeared when nothing had changed; it now follows a
  content hash of the built app.
- Pins are checked again right after the notes folder is switched.

### Performance

- Signed-in `GET` answers under `/api/` are gzip-compressed (pages, writes,
  sign-in and `/mcp` are not), about a twelfth of the size for activity pages.
- Activity shows the newest page at once, fills the range behind it and
  remembers each range.
- The boot splash is plain HTML that paints at once and leaves as soon as the
  app is ready.


## [1.3.8] - 2026-10-21

A security and reliability pass: dependencies checked against published
advisories, Memora's own code reviewed for common vulnerability classes, and a
long load test for leaks. This covers what was found; it is not a guarantee
that nothing else is there.

### Security

- Dependencies: updated rustls-webpki (RUSTSEC-2026-0382) and webpki-roots
  (RUSTSEC-2026-0381), used by the release check and OAuth metadata fetch, and
  zip (RUSTSEC-2026-0367, -0368, -0369; Memora never extracted archives, so it
  was not exposed). `cargo audit` and `npm audit` now run in CI, Dependabot is
  on, GitHub Actions are pinned to commits, and the Docker image is based on
  Debian 13.
- A note containing a crafted embed could crash the server every time it was
  viewed. Fixed.
- Behind a reverse proxy, a client-sent `CF-Connecting-IP` or `X-Real-IP` could
  choose the caller's address, including `127.0.0.1`, and skip sign-in rate
  limits. Memora now uses the right-most `X-Forwarded-For` entry that is not a
  trusted proxy and ignores loopback addresses in headers.
- Many failed sign-ins no longer lock the owner out: the server slows down
  instead, and a correct password from a device without recent failures still
  works. A wrong setup code no longer closes the setup window on the first try.
- OAuth client registration is rate-limited per address and unused clients are
  removed after an hour. The public client metadata fetch also refuses IPv4
  addresses wrapped in IPv6 (such as NAT64).
- Paths that pointed at `.git` or other store files through a symlink or a
  Windows short name (`GIT~1`), and respelled paths that slipped past soft
  locks, are refused. Windows device names, `:` streams and trailing dots or
  spaces are refused too.
- Privacy rules now also cover the trash, the activity log of `create_memory`,
  the history of a hidden note's former path, and `import_memory` replies.
- Text replacements (`bulk_replace`, patch `replace`, templates) are capped so
  they cannot exhaust memory.
- `/logout` accepts POST only, with the same-origin check. `/_bus` refuses
  requests made by a browser.
- Folder colours and icons read from `.folders.json` are validated.
- The state folder is tightened to owner-only, and Memora's own files in the
  vault (`.events.jsonl`, `.locks.json` and others) are created owner-only.

### Fixed

- `memora.log` grew without limit (one line per MCP request); it is now
  bounded. The server raises its open-file limit so connection spikes do not
  run out of file handles.
- Memora's own files (`.events.jsonl`, `.locks.json`) were committed to the
  vault's git history on every write.
- The activity log endpoint kept every parsed event of its window in memory.
- Leaving the Brain view kept its node card and controller in memory, and a
  paused Activity page queued events without limit.

### Changed

- The npm package needs Node.js 22 or newer (18 and 20 no longer get security
  updates).

## [1.3.7] - 2026-10-21

### Added

- Drag and drop in the sidebar tree, with the mouse, a pen or touch (hold for a
  moment, then drag): drop on a folder to move into it, on a note to move into
  that note's folder, or on "All nodes" to move to the top level. A hint says
  where the item will go, places it cannot go are marked, the list scrolls when
  you drag near its top or bottom edge, and a closed folder opens when you hold
  over it. Every drop asks "Move "X" to "Y"?" first; Escape cancels a drag.
- A folder picker shaped like the sidebar tree in New node, Move to, Move
  contents to and the folder delete dialog: expand and collapse, keyboard
  navigation, and a search that finds folders by name or path at any depth.
- `GET /api/folders` lists every folder you can see, empty ones included.

### Changed

- Very deep folder trees stay readable: indentation stops growing after six
  levels and deeper rows show their level; long names end with an ellipsis and
  show the full path on hover.

### Fixed

- A new subfolder could not be chosen in New node (it only listed top-level
  folders), and empty folders were missing from the sidebar, Move to and the
  folder delete dialog.
- A word made only of digits after `#` (for example "PR #2") was read as a tag.
- The sidebar kept jumping back to the top when the tree redrew.

## [1.3.6] - 2026-10-21

### Added

- Rows in the sidebar have a "⋯" button that opens the same menu as a right
  click. It shows on hover and keyboard focus, and always on touch screens.
- Copy path and Copy wikilink in every note and folder menu (sidebar, Nodes list,
  node cards and the reader), so you can point an agent at an exact note. Copy
  wikilink now copies the full path, e.g. `[[Projects/Launch plan]]`.
- Deleting a folder that holds notes now asks what to do with them: move them to
  the parent folder, the top-level folder, Root or any other folder, or send
  everything to `.Trash`. The MCP tool `delete_folder` and `/api/delete-folder`
  take the same choice as optional arguments (`into`, `mode: "trash"`); without
  them nothing changes.
- An "Update & uninstall" guide in the documentation (web, console and
  `docs/INSTALL.md`), including how to remove versions before 1.3.2 by hand,
  safely: it stops Memora, removes only Memora's program and state folder by
  exact path, asks before deleting, and keeps the vault unless you choose
  otherwise.
- A real "Page not found" / "Node not found" view instead of a silent redirect
  to Overview.

### Changed

- Windows is installed with npm (`npm install -g @codrihub/memora`); releases no
  longer carry a separate Windows zip. The npm package for Windows x64 is built
  and tested as before. Zips of 1.3.0 to 1.3.5 stay on their release pages.
- The note delete dialog says plainly that a note is deleted for good (there is
  no trash for single notes) and when an agent can still restore it.
- `memora-cli update`, `/update` and `/restart` detect how Memora was installed
  (npm, Docker, the installer, a release folder or a source build) and give the
  matching steps. The npm launcher and the Docker image set `MEMORA_INSTALL`.
- `memora-cli help` lists start, stop, restart, update and uninstall, and an
  unknown command prints the version and points to `memora-cli update`.

### Fixed

- An npm install was reported as "built from source" by `/update`, and
  `/restart` suggested systemctl on Windows.
- `memora-cli start`, `stop`, `restart` and `uninstall` without `--state` could
  act on another install's running server (for example a systemd service). They
  now name the state folder and service first, and refuse to drive a service
  that belongs to a different kind of install.
- `#tags` inside inline code, code blocks, URLs (`…#install`) and link targets
  were read as tags, and a tag written twice was listed twice. Tag rename and
  merge no longer rewrite text in code or URLs either.
- Activity: rows of read-only calls (including `pin`/`unpin`) no longer stay
  "running"; the Live popover only says "now" for agents that are active; agent
  colours match everywhere; counts that may be cut off by the log limit show
  "2,000+".
- The sidebar footer lines no longer overlap when they switch.
- Nodes list excerpts load as rows come into view instead of queueing; folder
  paths and tags end with an ellipsis on phones.
- Agent labels in the brain no longer cover the map controls on phones, and the
  Overview Agents card no longer shows 0 while loading.

## [1.3.5] - 2026-10-20

### Fixed

- Memora slowed to a crawl under steady agent traffic: with a few hundred notes
  and a few MCP calls per second, the web UI (tree, notes, agents) took tens of
  seconds to answer. Tag lookups (`search_by_tag`, `list_tags`) re-rendered every
  note while holding the vault lock, MCP calls and vault reads blocked the
  server's async workers, and the note view walked the vault once per link. Tag
  lookups now read the note cache, reads run off the async workers on a snapshot
  of the vault, and a write refreshes only the note it changed. Under the same
  traffic the tree and note requests answer in about 20 ms instead of 20-35 s.
- The node card in Brain, Graph and Canvas no longer flashes its loading state
  and refetches the note on every realtime update; it refreshes only when that
  note changes.
- The Tags page builds its index in one request instead of one per note.

## [1.3.4] - 2026-10-20

Every MCP tool was tested against bad, missing, hidden and extreme input. This
release fixes what that found. Some calls that used to be accepted, and did
something other than what was asked, are now refused with a clear message.

### Added

- Agent instructions come in five styles: Balanced (recommended), Remember
  everything, Private, Session journal and Read only, each in a full and a
  short version, on the docs page, in the connect guide and in the console.
  Remember everything warns that secrets end up as plain Markdown and how to
  hide them with privacy rules. Where to paste covers more clients.
- The live panel in the header opens an agent's page; in Activity, an agent's
  name on any row, the event drawer and an agent's activity page do too.
- `list_trash` (MCP): the notes in the trash, with where they came from.
- Version history can be turned on with a plain `git init` in the vault;
  `docs/CONFIGURATION.md` explains how.

### Changed

- `tools/call` checks arguments against the tool's schema: unknown names,
  missing required arguments, wrong types, values outside an enum and numbers
  below the minimum are refused. Every tool error starts with the tool name.
- Search no longer keeps a `.fts.db` index. Search and the graph, query and
  digest tools read one in-memory cache that follows the files on disk, so
  results are right at startup and include notes changed outside Memora.
  Old `.fts.db` files are removed.
- `bulk_delete` moves notes to the trash, and refuses the whole call when any
  path is wrong. `restore_trash` puts a note back where it was.
- Moving or renaming a note or folder rewrites the wikilinks that pointed to
  it, in MCP and in the web UI; results report `links_updated`.
- `delete_folder` moves notes to the parent folder and keeps their subfolders.
- Soft locks are enforced: an agent cannot write to a note another agent has
  locked, and only the holder (or the owner) can release a lock.
- Tags may contain letters, digits and `- _ / .`; tag tools ignore case.
  Frontmatter fields refuse line breaks.
- `follow_ups` returns `{notes, count, truncated}` and takes `limit`; it also
  counts `waiting` and `blocked`. `digest` reports all events and takes `limit`.
- Export and import use an exchange folder inside the state folder (0700),
  not a folder shared by every instance in `/tmp`.
- `template_create` only reads templates from `Templates/`.

### Fixed

- `move_memory` without `folder` moved the note to the top level, and
  `create_memory` with an unknown argument created the note somewhere else.
- `bulk_replace` with an empty `find` inserted text between every character.
- Tags or fields with line breaks or YAML characters could break a note's
  frontmatter; `mention_agent` could add fake mention lines.
- `privacy_set` with an empty agent list removed the rule, exposing a hidden
  folder; an agent could take another agent's display name or "owner".
- An agent could release or create locks in another agent's name.
- `template_create` could read any note, including hidden ones.
- Search snippets mixed highlight tags with raw note HTML.
- `get_subgraph` reversed edges, dropped one side of two-way links and
  returned one node too many; nested folders were ignored by `query_memory`,
  `digest`, `bulk_replace` and `bulk_delete`; `list_memory` showed nested
  notes under their top-level folder.
- `merge_memory` skipped missing sources silently, merged a note into itself
  and pasted frontmatter into the body; `batch_create` ignored typos.
- `create_folder` accepted `Root`; `move_folder` into a note created a folder.
- History tools returned empty results when the vault has no git repository;
  they now say version history is off. `snapshot` explains its refusals.
- Many tools returned an empty success for paths that do not exist; they now
  say what is missing.
- Parallel calls of one tool could close each other's rows in Activity.
- `batch_create` did not tell open browsers about the notes it created.

## [1.3.3] - 2026-10-20

### Added

- Agents see new tools without reconnecting. The MCP session id now carries
  the tool catalog it was issued for; when tools are added or switched off
  (after an update, or in Settings), the next request on an older session is
  answered as a short SSE stream that first sends
  `notifications/tools/list_changed`, once, and then the normal response.
  `initialize` advertises `tools.listChanged: true`. Old sessions are never
  refused, so clients that do not re-initialize keep working. This is what
  made `list_pins`, `pin` and `unpin` missing for agents connected before
  1.2.2.
- Pins animate when they are added, moved or removed, in every open browser,
  and a toast names the agent or person who pinned or unpinned (following the
  activity toast setting).
- `memora-cli stop` stops a background server gracefully on every OS through
  `POST /_stop`, a loopback-only request that needs the token the server
  writes to `<state>/stop.token`. It falls back to SIGTERM or `taskkill`.

### Fixed

- Windows: `memora-cli stop` without `--force` could not stop a server it
  started, because Windows refuses a polite `taskkill` for a process without
  a console.
- Windows: `memora-cli start` handed its console pipes to the server, so a
  script or CI step reading its output waited until the server exited.
- Windows: the vault chooser in the browser (first run and Settings) refused
  paths such as `C:\Users\you\memora`; it accepts drive and UNC paths.
- Windows: `memora-cli db backup` always failed with "Access is denied",
  which also stopped the final backup during uninstall (nothing was
  deleted). `db restore` finds a server started by `memora-cli start` and
  says clearly when the database is in use.
- Windows: paths are stored and printed without the `\\?\` prefix
  (`memora-cli vault`, uninstall output, the npm assets path in the log).
- Windows: Ctrl+C in the console restores the console input mode, so the
  shell never stays without echo after a password prompt.

## [1.3.2] - 2026-10-20

### Added

- `memora-cli start`, `stop` (`--force`), `restart` and `uninstall`, and
  `/start`, `/shutdown` (alias `/stop`), `/restart` and `/uninstall` in the
  console. They detect how the install runs: a systemd service is driven
  with `systemctl`; an npm, release zip or source install runs the server in
  the background with `memora.pid` and `memora.log` in the state folder;
  inside Docker the console prints the host commands.
- Uninstall explains what it removes, then offers a checklist (space to
  select) to also delete the settings and accounts and the vault. Both are
  kept by default; deleting the vault needs its folder name typed, a final
  database backup is offered before the state goes, and system folders, the
  home folder and the program folder are never deleted. Without a terminal
  it needs `--yes` and only deletes what `--delete-config` and
  `--delete-vault` say.
- `/guide` gains a "Run and manage the server" step; `memora-cli docs manage`
  covers it per install.

### Changed

- The install guide's introduction names Windows and the npm and zip
  installs and leads with `memora-cli setup`.

## [1.3.1] - 2026-10-20

### Added

- Shut the server down from the browser: Settings, Server, Shut down (owner
  only, after a confirmation). The server stops gracefully and exits with
  status 0. When systemd (`Restart=always`) or Docker starts it again, the
  confirmation says so and shows the stop command to use instead.
  `POST /api/server/shutdown` refuses API keys and cross-site requests.
- One floating back-to-top button on every scrolling page, at the bottom
  right and above the tab bar on phones.

### Changed

- The welcome screen of a new instance is a wider two-column card, and its
  steps use `memora-cli setup` (it prints the code and the link) with the
  install's own command prefix.
- At tablet widths the profile menu opens as a popover next to the sidebar
  instead of a bottom sheet.
- README and the install guide list start, stop and restart per install.

### Fixed

- Code in reading themes: inline code and code blocks take the theme's
  colours (Paper on the dark app was 1.3:1, now about 12:1).
- The `web/node_modules` symlink of a work tree slipped into 1.2.3; it is no
  longer tracked and the ignore rules now match a folder or a link.

## [1.3.0] - 2026-10-19

### Added

- Native Windows support: `memora` and `memora-cli` build and run on Windows
  10/11 (x64), and `npm install -g @codrihub/memora` installs the new
  `@codrihub/memora-win32-x64` package there. The release workflow builds it
  with a static C runtime.
- A Windows zip on every GitHub release
  (`memora-<version>-x86_64-windows.zip`, listed in `SHA256SUMS`) with
  `memora.exe`, `memora-cli.exe` and the web UI: unzip and run, no installer
  or Node needed.

### Changed

- On Windows, `memora-cli` runs database work in-process (there is no root
  privilege drop), reports state files as private, and finds `sqlite3.exe`
  on `PATH` for `db shell`.
- The vault folder may be a Windows absolute path (`C:\...` or
  `\\server\share`). Migration 8 rebuilds the `settings` table so the
  database accepts it; Unix paths are unchanged. On Windows, system folders
  (`%SystemRoot%`, `%ProgramFiles%`, `%ProgramData%`) are refused as vaults.
- `memora` finds its web UI in an `assets` folder next to the executable
  (an unpacked release zip or tarball) when `MEMORA_ASSETS` is not set.

### Fixed

- The Windows system-folder check compares paths without regard to case, so
  `C:\Windows` is refused even when `%SystemRoot%` reads `C:\WINDOWS`.

## [1.2.3] - 2026-10-19

### Added

- Pins are saved on the server instead of in each browser. They follow a
  note or folder when it is renamed, moved, trashed or deleted (including
  everything inside a moved folder), show on every device, and update live
  in open browsers. A pin whose item disappeared outside Memora stays
  visible as "Not found" with a remove button. Existing browser pins are
  uploaded once. Migration 7 adds the `pin` table.
- Pins over HTTP (`GET`/`PUT /api/pins`, `POST /api/pins/pin`,
  `POST /api/pins/unpin`, signed-in owner only) and over MCP: `list_pins`
  (read), `pin` and `unpin` (write), under the usual key scopes, tool grants
  and privacy rules.

### Changed

- Install in three steps: one command (the installer, a single
  `docker run` with named volumes, or npm), `memora-cli setup` for a
  one-time code, then the link it prints. README, the install guide and the
  in-app Get started page lead with it.
- The desktop sidebar is a little wider (288 px) and the profile menu fits
  its width. While dragging onto Pinned, only the drop box is highlighted.

### Fixed

- `patch_memory`: an op missing a required field is an error instead of an
  empty value. A `replace` without its replacement used to delete the
  matched text; an empty `find` or one that matches nothing now fails too.
  `replace` accepts `replace` as an alias of `with`, and the tool
  description lists every op and its fields.
- Wikilinks written as `[[target\|alias]]` (the escape used inside tables)
  no longer count the backslash as part of the target, so the graph,
  backlinks and broken-link checks see the right note.
- `docker-compose.yml` pointed at an old image; it now follows the release.

## [1.2.2] - 2026-10-19

### Added

- npm install for Linux x86_64 and arm64: `npm install -g @codrihub/memora`
  provides the `memora` and `memora-cli` commands. npm picks the matching
  `@codrihub/memora-linux-x64` or `-linux-arm64` package with the prebuilt
  release binaries; nothing is downloaded by an install script. The web UI
  ships in the package. Other platforms get a clear message pointing to
  Docker or a source build. The release workflow builds, smoke tests and
  publishes the packages at the release version when the `NPM_TOKEN` secret
  is set.
- `memora-cli update` recognises an npm install and prints the npm command
  to update it.

## [1.2.1] - 2026-10-19

### Changed

- Each agent has its own page at `/agents/<id>` with tabs for Overview,
  Setup, Activity, Access and Settings, each with its own address, instead
  of a long sheet. Overview shows its stats, recent calls, app, access and
  key; Activity groups calls by day with search, status and range filters.
- An agent's app is locked once it is known. Setup shows only that app's
  guide; there is no switching an agent to another app any more. A guessed
  app is confirmed once, and an agent without an app picks it once. For
  another app or device, create a new agent.
- New agents are made on a page at `/agents/new` with a stepper that stays
  in view, a summary panel, and a recommendation of one agent per app or
  device so Activity shows who did what. Old `/agents#connect` links still
  work.

### Fixed

- Tables: an aliased wikilink such as `[[Folder/Note|name]]` in a cell no
  longer splits the cell and adds a column. Escaped pipes (`\|`) work, and
  rows with too few or too many cells fit the header.

## [1.2.0] - 2026-10-18

### Added

- Settings, Notifications: turn agent activity toasts off for every agent,
  or for single API keys. The main switch always wins: when it is off, no
  activity toast appears, even for keys that are turned on.
- Node editor: Save and Cancel buttons. On phones they sit in a large bar
  pinned to the bottom of the screen while editing. Cancel asks before
  discarding changes, Esc cancels, and Ctrl+S saves without closing.

### Changed

- The node editor no longer saves while you type; changes are saved with
  Save or Ctrl+S, and closing the tab with unsaved changes asks first.
  Leaving the node still keeps your changes.

## [1.1.5] - 2026-10-18

### Fixed

- Folder icons given by name (for example `credit-card`, `cpu` or `key`, as
  agents often set them) showed the name as text. More icons are built in,
  common names and aliases map to them, and an unknown name falls back to
  the folder icon. The `set_folder_meta` MCP tool lists the icon names.

## [1.1.4] - 2026-10-18

### Fixed

- "On this page" in the node reader and the documentation: the last
  sections are now marked when scrolled to the bottom, a clicked entry is
  marked right away and stays marked while the page scrolls to it, and the
  current section is picked earlier while scrolling.

### Changed

- README: a centered header with the logo, badges and links, and screenshots
  as JPEG so they display everywhere.

## [1.1.3] - 2026-10-18

### Fixed

- After an update, a normal reload or a hard reload could show the offline
  page. The service worker now only serves the offline page when the server
  really cannot be reached (after a retry); pages, scripts and styles always
  come from the network, the app script URL carries a content hash, and the
  service worker itself is never served from the HTTP cache.
- The offline page retries on its own and returns as soon as the server is
  back.

## [1.1.2] - 2026-10-18

### Changed

- Agents & API keys page redesigned: a stats strip (agents, active now, calls
  in 24 hours, MCP endpoint), and an agents list that is a table on wide
  screens, condensed rows on tablets and cards on phones, with the app each
  agent uses, its status, access summary, a 24-hour sparkline and last call.
- Clicking an agent opens a detail sheet with its stats, the app it is used
  with, access, key details, activity and every action (rename and color,
  show key, new key, turn off or on, delete, edit permissions, set up again).
- Connecting an app: pick the app, name the agent and choose Read & write,
  Read only or Custom access, then follow the setup with the new key filled
  in and a live "Connected" check. Setting up an existing agent goes straight
  to its app, with an inline unlock for a sealed key.
- Permissions editor: a live summary, capability toggles with plain
  descriptions, and a searchable tool picker grouped by category.
- Every dropdown in the web UI is a custom, keyboard-accessible select that
  works inside sheets and opens as a bottom sheet on phones.

## [1.1.1] - 2026-10-18

### Added

- Documentation in the web UI at `/docs`: getting started, agent
  instructions, connecting agents, install, configuration, MCP, a live tool
  reference, API, security, deployment, architecture, database, changelog and
  keyboard shortcuts, with search, an on-page table of contents and copy
  buttons. Reachable from the profile menu, the help dialog, the search
  palette and Settings.
- `/docs` in the setup console and `memora-cli docs [topic]`: the same topics
  in the terminal, including the recommended agent instructions.
- Recommended agent instructions (a full and a short prompt) that tell an
  agent to recall from Memora before answering and to save what is worth
  keeping, with where to paste them for each client.

### Changed

- Connecting an app is a four-step wizard (app, key, set up, instructions)
  instead of a sideways carousel: searchable app grid, inline key creation,
  filled-in config with a copy button, a live "Connected" check and the
  agent instructions. `/agents#connect` opens it directly.

## [1.1.0] - 2026-10-18

### Changed

- Search engines and AI crawlers are kept out of every page: `robots.txt`
  now disallows the whole instance (with explicit rules for common AI
  crawlers), and every response and page carries
  `noindex, nofollow, noarchive, nosnippet, noimageindex`.
- README: one-command install and screenshots of the web UI.

## [1.0.0] - 2026-10-18

First public release.

### Added

- Vault of plain Markdown files with folders, wikilinks, tags, backlinks,
  pins, trash and history.
- MCP server over Streamable HTTP with 71 tools (read, search, write, organize,
  graph, interop) and admin tools for keys and tool switches.
- API keys per agent with scopes (`mcp`, `read`, `write`, `admin`), per-key tool
  lists, global tool switches, key rolling and revocation. MCP tools that change
  the vault require the `write` scope.
- OAuth 2.1 sign-in for MCP clients (authorization code with PKCE, dynamic
  client registration, client metadata documents).
- Per-agent privacy for folders and notes; rules follow renames and moves.
- Access rules by IP, network, range or domain, first match wins.
- Web UI: Overview, Brain (3D), Graph, Canvas, Nodes with reader and editor,
  Tags, Activity with per-agent pages, Agents and API keys, Tools, Access rules
  and Settings; light, dark and system themes; installable PWA.
- Activity log of every agent call with filters, export and retention settings.
- State in one SQLite database (`<state>/memora.db`) with migrations, backup,
  restore and integrity check.
- `memora-cli` with an interactive setup console (`/welcome`, `/setup`, `/web`,
  `/keys`, `/tools`, `/mcp`, `/status`, ...), one-time setup codes and updates.
- Release check: the server looks up the newest GitHub release every 6 hours
  and the web UI shows when an update is available (`MEMORA_UPDATE_CHECK=false`
  turns it off).
- Docker image, Docker Compose file and an installer script with checksum
  verification.

[2.0.1]: https://github.com/Codrihub/memora/releases/tag/v2.0.1
[2.0.0]: https://github.com/Codrihub/memora/releases/tag/v2.0.0
[1.3.8]: https://github.com/Codrihub/memora/releases/tag/v1.3.8
[1.3.7]: https://github.com/Codrihub/memora/releases/tag/v1.3.7
[1.3.6]: https://github.com/Codrihub/memora/releases/tag/v1.3.6
[1.3.5]: https://github.com/Codrihub/memora/releases/tag/v1.3.5
[1.3.4]: https://github.com/Codrihub/memora/releases/tag/v1.3.4
[1.3.3]: https://github.com/Codrihub/memora/releases/tag/v1.3.3
[1.3.2]: https://github.com/Codrihub/memora/releases/tag/v1.3.2
[1.3.1]: https://github.com/Codrihub/memora/releases/tag/v1.3.1
[1.3.0]: https://github.com/Codrihub/memora/releases/tag/v1.3.0
[1.2.3]: https://github.com/Codrihub/memora/releases/tag/v1.2.3
[1.2.2]: https://github.com/Codrihub/memora/releases/tag/v1.2.2
[1.2.1]: https://github.com/Codrihub/memora/releases/tag/v1.2.1
[1.2.0]: https://github.com/Codrihub/memora/releases/tag/v1.2.0
[1.1.5]: https://github.com/Codrihub/memora/releases/tag/v1.1.5
[1.1.4]: https://github.com/Codrihub/memora/releases/tag/v1.1.4
[1.1.3]: https://github.com/Codrihub/memora/releases/tag/v1.1.3
[1.1.2]: https://github.com/Codrihub/memora/releases/tag/v1.1.2
[1.1.1]: https://github.com/Codrihub/memora/releases/tag/v1.1.1
[1.1.0]: https://github.com/Codrihub/memora/releases/tag/v1.1.0
[1.0.0]: https://github.com/Codrihub/memora/releases/tag/v1.0.0
