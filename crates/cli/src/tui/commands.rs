//! The console's command table, `/help` and the `/` command picker.

use anyhow::Result;
use console::style;
use dialoguer::theme::ColorfulTheme;
use dialoguer::Select;

/// A console command: name, arguments, one-line summary for the list, and the
/// longer explanation shown by `/help <command>`.
pub(super) struct Cmd {
    pub name: &'static str,
    pub args: &'static str,
    pub group: &'static str,
    pub short: &'static str,
    pub long: &'static str,
}

#[rustfmt::skip]
pub(super) const COMMANDS: &[Cmd] = &[
    Cmd { name: "/welcome", args: "", group: "Start here",
        short: "what Memora is and why: set up once, use everywhere",
        long: "Five short screens, the same as /welcome in the browser: what Memora is,\n\
               why one shared memory beats setting up every agent again, how to reach it\n\
               from anywhere (local network or a tunnel), what is inside, and where to\n\
               start. Enter or the right arrow moves on, left goes back, s skips.\n\
               It opens by itself the first time the console starts." },
    Cmd { name: "/guide", args: "", group: "Start here",
        short: "step-by-step walkthrough for this instance",
        long: "Reads the current state (not set up, set up or locked) and tells you\n\
               the next steps. When nothing is set up yet, it offers to start /setup." },
    Cmd { name: "/docs", args: "[topic]", group: "Start here",
        short: "documentation: setup, agents, prompts, keys, fixes",
        long: "Opens a menu of topics (arrow keys, Enter to read, Esc to close):\n\
               getting started, connecting agents, the recommended agent instructions,\n\
               keys and permissions, commands, backups and updates, running and\n\
               removing the server, troubleshooting.\n\
               /docs <topic> prints one directly, e.g. /docs prompt or /docs 7.\n\
               The same pages: `memora-cli docs [topic|all]`. Full docs: <base>/docs." },
    Cmd { name: "/web", args: "", group: "Start here",
        short: "one-time code to set up or reset in the browser",
        long: "Opens a window (default 5 minutes, 1-60) and prints a one-time code.\n\
               Open the login page, enter the code, then choose username and password.\n\
               Without an owner it is a setup window, otherwise a password reset window.\n\
               After a few wrong codes from one address you wait before the next try." },
    Cmd { name: "/setup", args: "", group: "Start here",
        short: "create the owner account (terminal or browser)",
        long: "First-run setup. Choose the vault folder now or later in the browser,\n\
               then create the owner here (username and password) or through a\n\
               browser window (/web)." },
    Cmd { name: "/status", args: "", group: "Start here",
        short: "owner, vault, window and lock, explained",
        long: "State dir, vault, owner, window and lock, each with a short explanation." },
    Cmd { name: "/needs", args: "", group: "Start here",
        short: "what waits for you, each with what to do about it",
        long: "Changes to approve, a backup that failed, an agent that was refused today,\n\
               one that never connected, changes made outside Memora, storage that is\n\
               almost full, a new version. Pick one to deal with it. The start screen\n\
               says when something waits." },
    Cmd { name: "/news", args: "", group: "Start here",
        short: "what is new in this version", long: "" },
    Cmd { name: "/reset", args: "[name]", group: "Account and access",
        short: "set a new owner password (asks first); name = the username",
        long: "Sets a new owner password here, or opens a password reset window.\n\
               Username: press Enter to keep it. Password: leave it empty to cancel.\n\
               A reset signs out every device (recorded in /activity).\n\
               /reset name changes only the username, and devices stay signed in." },
    Cmd { name: "/keys", args: "", group: "Account and access",
        short: "your agents: keys, permissions, setup steps, delete",
        long: "Lists every API key: what it may do, how many tools it may use, and\n\
               when and from which IP it was last used. Create a key, turn one off\n\
               without deleting it, rename it, or delete it (it goes to the trash;\n\
               Trash in the same menu restores it or deletes it for good).\n\
               Setup steps shows what to do in each app, with the key filled in, and\n\
               waits until it connects. Show the key asks for your password; New\n\
               secret stops the old one at once. Ready-made lists give an agent only\n\
               the tools for reading, notes or boards. Tools on demand makes its\n\
               requests smaller. Always give sources makes it say where a note comes\n\
               from.\n\
               Manage -> Permissions asks what the key may do (use MCP tools, read\n\
               notes over the HTTP API, change notes over HTTP and MCP, admin),\n\
               whether an agent that may not change notes asks first, and\n\
               which tools it may use (all, or only the ones you tick). MCP tools\n\
               that change the vault also need write. New keys get everything\n\
               except admin unless you pick something else when creating them.\n\
               Tools switched off in /tools stay off for every key." },
    Cmd { name: "/sessions", args: "", group: "Account and access",
        short: "signed-in devices: name one, see what it did, sign out",
        long: "Lists every browser session (device, IP, sign-in time, last activity).\n\
               Pick one to sign it out, to give it a name (the browser shows it too), or\n\
               to see what came from its address. Or sign out every device. The id\n\
               column is the short session id that /logout also accepts." },
    Cmd { name: "/access", args: "[test ADDRESS]", group: "Account and access",
        short: "which addresses reach Memora: allow, block, test",
        long: "A list checked from the top before anyone sees the sign-in page; the first\n\
               rule that fits decides, and the last line decides for everything else.\n\
               Match one address, a network, a run of addresses, the web address people\n\
               type, or everyone. Add, change, move, turn off or delete a rule.\n\
               This computer always gets in, and /access works with the web app out of\n\
               reach or the server stopped: use it here when you locked yourself out.\n\
               /access test 203.0.113.7   what that address would get, and why" },
    Cmd { name: "/logout", args: "<#|id|all>", group: "Account and access",
        short: "sign out device # or id from /sessions, or all",
        long: "Examples:  /logout 2         signs out device #2 from /sessions\n\
               \x20          /logout 3fa9c2d1  signs out the session with that id\n\
               \x20                            (8 or more characters)\n\
               \x20          /logout all       signs out every device (asks first)\n\
               The device is signed out at once; its next request needs a new sign-in." },
    Cmd { name: "/activity", args: "[N|fail|ai]", group: "Account and access",
        short: "security log; ai = what your agents read and changed",
        long: "Newest first, with time, IP and user. /activity 100 shows more;\n\
               /activity fail shows only failures (wrong passwords, wrong codes,\n\
               invalid API keys).\n\
               /activity ai            what agents and Mnemo did today\n\
               /activity ai 7d         the last 7 days; also yesterday, all\n\
               /activity ai refused    only what was refused, and why\n\
               /activity ai Laptop 7d  one agent\n\
               Pick an entry to see its notes and, with version history on, the text\n\
               it changed, and to go back to before it." },
    Cmd { name: "/close", args: "", group: "Account and access",
        short: "close an open setup/reset window (code stops working)",
        long: "Closes the window without locking. Use it when you opened one by\n\
               mistake or no longer need it." },
    Cmd { name: "/unlock", args: "", group: "Account and access",
        short: "lift the lock, when /status says locked",
        long: "A locked instance keeps the web app, the API and agents on hold. An expired\n\
               setup window no longer locks; older versions did. /unlock lifts the lock;\n\
               the owner account and password stay as they are." },
    Cmd { name: "/cooldowns", args: "", group: "Account and access",
        short: "end the login cooldown after failed attempts",
        long: "Wrong passwords or codes put the caller on a 5, 10, then 15 minute\n\
               cooldown. Use this when it was you. The running server confirms within\n\
               a few seconds; cooldowns live only in its memory, so with no server\n\
               running there is nothing to clear." },
    Cmd { name: "/find", args: "[words]", group: "Notes",
        short: "search your notes and open one",
        long: "Type words, #tag or in:folder. Pick a note to read it; what you can do\n\
               with it is below its text. Back goes to what was found.\n\
               /find launch in:Work    /find #decision" },
    Cmd { name: "/note", args: "[path|new]", group: "Notes",
        short: "read a note, write one, change it",
        long: "/note Work/Plan opens that note, /note plan searches for it. Then: edit it\n\
               in your own editor ($EDITOR, else nano or vi), add a line, rename or move\n\
               it (links to it follow), tags, sources, pin, earlier versions, links, who\n\
               can see it, duplicate, or move it to the Trash.\n\
               When the note changed while you wrote, you are asked; what you typed is\n\
               never lost.\n\
               /note new [title]   write a new one" },
    Cmd { name: "/folders", args: "[path]", group: "Notes",
        short: "walk through your folders; add, rename, move, delete",
        long: "Shows what is in a folder, one level at a time. Enter opens a folder or a\n\
               note. Change this folder: rename, move, move what is in it, say what it is\n\
               for, pin, who can see it, delete (its notes move elsewhere or to the\n\
               Trash)." },
    Cmd { name: "/tags", args: "[tag]", group: "Notes",
        short: "every tag and its notes; rename, join, remove",
        long: "Pick a tag to see its notes, or to rename it everywhere, join it with\n\
               another tag (this cannot be undone) or take it off its notes." },
    Cmd { name: "/pins", args: "", group: "Notes",
        short: "what you pinned: open it, change the order",
        long: "The same list as Pinned in the browser. Pin a note or a folder, move it up\n\
               or down, unpin it." },
    Cmd { name: "/links", args: "[path]", group: "Notes",
        short: "how notes are linked; links that lead nowhere",
        long: "/links Work/Plan    what links to it, what it links to, notes like it\n\
               /links              most linked notes, notes without links, links to notes\n\
               \x20                   that do not exist (create them), how two are connected" },
    Cmd { name: "/boards", args: "[name|new]", group: "Notes",
        short: "Kanban boards: lanes and cards, as text",
        long: "Pick a board, a lane, then a card: tick it, move it, change its text, date,\n\
               tags or checklist, archive or delete it. Add cards and lanes, set how many\n\
               cards a lane should hold, bring cards back from the archive.\n\
               /boards new [name]   make one" },
    Cmd { name: "/due", args: "", group: "Notes",
        short: "cards that are late, for today or the next 7 days",
        long: "From every board, the oldest first. Pick one to tick it, move it or give it\n\
               another date." },
    Cmd { name: "/history", args: "[path]", group: "Notes",
        short: "earlier versions of a note, and back to one",
        long: "Lists who changed the note and when. Pick a version to see what it changed,\n\
               what is different now, or its text, and to go back to it: that makes a new\n\
               version, so nothing is lost. Needs version history: run git init once in\n\
               the notes folder." },
    Cmd { name: "/privacy", args: "[path]", group: "Notes",
        short: "which agents can see a note or a folder",
        long: "Every agent, every agent except some, or only some. Mnemo counts as one.\n\
               A rule on a folder covers everything in it, now and later. You always see\n\
               everything. Without a path it lists the rules there are." },
    Cmd { name: "/image", args: "add FILE NOTE", group: "Notes",
        short: "put a picture from this machine into a note",
        long: "/image add ~/plan.png Work/Plan\n\
               Stores the picture beside the note and shows it at the note's end. PNG,\n\
               JPEG, WebP or GIF. Put quotes around a file name with spaces." },
    Cmd { name: "/trash", args: "", group: "Notes",
        short: "deleted notes: bring one back, or delete for good",
        long: "Bring a note back to its old folder or another one. Deleting for good also\n\
               erases every earlier version of it, and asks you to type DELETE." },
    Cmd { name: "/mcp", args: "", group: "Agents",
        short: "connect AI agents: MCP endpoint and client configs",
        long: "Prints the MCP endpoint and copy-paste configs for common MCP clients." },
    Cmd { name: "/approvals", args: "[history|agents]", group: "Agents",
        short: "what agents want to change: approve or reject",
        long: "An agent can ask first: what it wants to write waits here,\n\
               as on the Approvals page in the browser. Pick one to see every\n\
               line that would be different, then approve it, or reject it with a\n\
               reason the agent reads. When the note changed meanwhile, both changes\n\
               are kept, or you are asked first if they are in the same place.\n\
               /approvals history  what you approved and rejected\n\
               /approvals agents   for each agent: refused, waits for you, goes through" },
    Cmd { name: "/mnemo", args: "[setup|about|usage]", group: "Agents",
        short: "chat with Mnemo, the built-in notes agent",
        long: "Mnemo is the agent built into Memora: it finds, reads, writes, tags,\n\
               links, moves and tidies notes with Memora's own tools (no web, no shell,\n\
               no delete-for-good). It is the same Mnemo as in the browser: the same\n\
               chats, models and keys, and every action shows in Activity.\n\
               /mnemo opens a chat: pick a recent one or start a new one, then type.\n\
               In a chat, /help lists its commands: /model, /think, /read, /edit, /plan,\n\
               /skills, /chats, /save, /fleeting and more. Ctrl+C stops a reply.\n\
               /mnemo setup connects OpenAI, Anthropic or an OpenAI-compatible server\n\
               (API key, sealed on the server), fetches models, and pins, hides or\n\
               picks the default model, with its limits and abilities. It also has the\n\
               permission, your instructions, the models for pictures and speech, the\n\
               fallback models and the tools.\n\
               /mnemo about is what Mnemo knows about you.\n\
               /mnemo usage [today|7|30|90|all] shows the tokens used, by model,\n\
               provider and job.\n\
               Needs the server running (/start); the chat\n\
               uses a short console session that ends when you leave." },
    Cmd { name: "/schedules", args: "", group: "Agents",
        short: "prompts Mnemo runs by itself, every day, week or month",
        long: "Add a prompt and when it runs. It only reads unless you let it ask or\n\
               make changes, and stops at a token limit. Read what it\n\
               did, run one now, switch it off or change it." },
    Cmd { name: "/tools", args: "", group: "Agents",
        short: "MCP tools: switch tools on/off for every agent",
        long: "Lists every MCP tool by category, with ✓ on / ✗ off and what it does.\n\
               Tick the tools that stay on (one category at a time), enable all, or\n\
               switch off a whole category. A tool switched off is hidden from every\n\
               agent and API key and refused if called. Saved in the state database;\n\
               the running server applies it on the next request, no restart.\n\
               To limit a single key instead: /keys -> Permissions." },
    Cmd { name: "/vault", args: "", group: "Data and backups",
        short: "choose the vault folder (your markdown notes)",
        long: "Folder picker for the vault. A running server checks the folder and\n\
               switches at once, after you confirmed; otherwise it counts from the next\n\
               start. Notes are never moved or copied." },
    Cmd { name: "/backup", args: "[auto|list]", group: "Data and backups",
        short: "back up what you choose now; auto = by itself, list = see them",
        long: "One checked file in state/backups, right away: pick what goes in (settings\n\
               and agents, Mnemo, notes, earlier versions), how long it stays, and a\n\
               password if you like. Without a running server it copies the settings\n\
               and Mnemo only. /restore puts one back.\n\
               /backup list shows them, where they are, how to copy one to another\n\
               computer, and deletes one (it asks for your password).\n\
               /backup auto sets up backups that run by themselves: your notes, their\n\
               history and the database in one checked file, in a folder you choose on\n\
               the server, locked with a password of its own if you like. It asks for\n\
               your Memora password, as in the browser." },
    Cmd { name: "/restore", args: "", group: "Data and backups",
        short: "put a backup back, all of it or some parts",
        long: "From an automatic backup, a copy on this server or any backup file on it,\n\
               also one from another Memora. Pick what comes back: settings and agents,\n\
               Mnemo, notes, earlier versions. The server starts again by itself, and\n\
               what was replaced is kept." },
    Cmd { name: "/storage", args: "", group: "Data and backups",
        short: "how much room notes, images and chats take",
        long: "Each with its size and its limit. A limit of yours only warns; nothing is\n\
               deleted." },
    Cmd { name: "/outside", args: "", group: "Data and backups",
        short: "what changed in the vault folder without Memora",
        long: "Notes and folders that appeared, moved or were deleted by hand or by\n\
               another app, such as a sync tool. Mark one or all as seen." },
    Cmd { name: "/webhooks", args: "", group: "Data and backups",
        short: "tell your phone or another app when something happens",
        long: "A signed message to your phone, a chat, an automation or a program of\n\
               yours. Pick the app and it asks for what it needs. Each webhook has a\n\
               key of its own, and you pick what it is told about (whole categories\n\
               or single events), whose doings, in which folders, what a message may\n\
               say, and whether it goes out at once or as a summary every few\n\
               minutes. Send a test, then turn it on; pause it, give it a new key,\n\
               revoke or delete it any time. The guide: /docs webhooks" },
    Cmd { name: "/db", args: "[check|vacuum|backup|delete-backup]", group: "Data and backups",
        short: "check the database for damage, compact or back it up",
        long: "/db check   looks for damage, wrong file owners or permissions, size and\n\
               \x20           the age of the last backup; ✗ marks a problem, ! a warning.\n\
               /db vacuum  drops old log rows and compacts the file.\n\
               /db backup  same as /backup.\n\
               /db delete-backup NAME   deletes one backup, or every one with --all;\n\
               \x20           asks for the owner's password first.\n\
               All of these are safe while the server runs. To put a backup back:\n\
               /restore." },
    Cmd { name: "/certificates", args: "", group: "Server settings",
        short: "servers of your own that Memora trusts",
        long: "For a server at home or at work whose certificate is not from a public\n\
               authority: a model server, or where a webhook goes. Memora gets the\n\
               certificate from the server or reads your file, you compare its\n\
               fingerprint and say for which servers it counts. Certificates are\n\
               always checked; this only adds to what is trusted." },
    Cmd { name: "/settings", args: "", group: "Server settings",
        short: "name, language, sign-in time, activity log, image size",
        long: "Settings that count at once: the server's name, the language new devices\n\
               start in, when a device is signed out, how much activity is kept, and the\n\
               largest image. Lower log limits delete old entries, so you are asked." },
    Cmd { name: "/config", args: "", group: "Server settings",
        short: "server settings (port, domain, base URL...)",
        long: "Server settings are stored in the state database and override the\n\
               server's environment. After a change, /config offers /restart so the\n\
               server loads the new values. Secrets are never stored: \"create a\n\
               default API key\" makes a key and shows it once (it then lives in\n\
               /keys); the owner password is set with /setup or /reset." },
    Cmd { name: "/start", args: "", group: "Run the server",
        short: "start the server",
        long: "Systemd service: systemctl start (needs root, sudo memora-cli).\n\
               npm, release zip, Windows or source: runs memora in the background\n\
               with this console's settings; log in state/memora.log, pid in\n\
               state/memora.pid. Refused when a server already answers on the port.\n\
               Docker: prints the host command (docker start memora).\n\
               Same as `memora-cli start`." },
    Cmd { name: "/shutdown", args: "[force]", group: "Run the server",
        short: "stop the server (also /stop)",
        long: "Systemd service: systemctl stop (needs root).\n\
               Started with /start: asks it to stop and waits up to 10 seconds;\n\
               if it is still running it asks before ending it (/shutdown force\n\
               ends it without asking). A server started by hand in a terminal is\n\
               stopped with Ctrl+C there. Docker: prints docker stop memora.\n\
               Same as `memora-cli stop [--force]`." },
    Cmd { name: "/restart", args: "", group: "Run the server",
        short: "stop, then start; loads changed settings",
        long: "Restarts the systemd unit running memora (needs root), or stops and\n\
               starts the server that /start launched. In Docker it prints the\n\
               command to run on the host. Same as `memora-cli restart`." },
    Cmd { name: "/uninstall", args: "", group: "Run the server",
        short: "remove Memora; settings and notes stay unless picked",
        long: "Explains what goes for this install, then asks what else to delete:\n\
               settings and accounts (the state folder) and the vault notes, both\n\
               unticked, so by default only the program goes. Deleting the state\n\
               writes a final database backup first; deleting the vault asks you to\n\
               type its folder name. Native installs run install.sh --uninstall;\n\
               npm installs end with npm uninstall -g @codrihub/memora; in Docker\n\
               it prints the host commands. Same as `memora-cli uninstall`." },
    Cmd { name: "/update", args: "", group: "Updates",
        short: "check for a newer release and upgrade this install",
        long: "Checks GitHub Releases. On a native install it shows what is new, asks,\n\
               then runs the installer: download, checksum, atomic swap, server\n\
               restart. Your data stays. In Docker it prints the docker compose\n\
               commands instead. Needs root to upgrade (sudo memora-cli)." },
    Cmd { name: "/clear", args: "", group: "Console",
        short: "clear this terminal screen", long: "" },
    Cmd { name: "/help", args: "[command]", group: "Console",
        short: "this list; /help <command> explains one", long: "" },
    Cmd { name: "/quit", args: "", group: "Console",
        short: "leave the console (also /exit or Ctrl-D)", long: "" },
];

/// `/help` lists every command; `/help <command>` explains one.
pub(super) fn help(topic: Option<&str>) {
    if let Some(t) = topic {
        let mut want = if t.starts_with('/') {
            t.to_string()
        } else {
            format!("/{t}")
        };
        if want == "/stop" {
            want = "/shutdown".into();
        }
        match COMMANDS.iter().find(|c| c.name == want) {
            Some(c) => {
                println!("{} {}", style(c.name).cyan().bold(), style(c.args).cyan());
                println!("  {}", c.short);
                for l in c.long.lines() {
                    println!("  {}", style(l).dim());
                }
            }
            None => println!("No command {want}. Type /help for the list."),
        }
        return;
    }
    let mut group = "";
    for c in COMMANDS {
        if c.group != group {
            group = c.group;
            println!();
            println!("{}", style(group).bold());
        }
        let left = format!(
            "{}{}{}",
            c.name,
            if c.args.is_empty() { "" } else { " " },
            c.args
        );
        println!("  {}  {}", style(format!("{left:<20}")).cyan(), c.short);
    }
    println!();
    println!("{}", style("Examples").bold());
    for (ex, what) in [
        ("/guide", "what to do next on this instance"),
        ("/docs prompt", "instructions to paste into your agent"),
        ("/web", "get a one-time code, finish in the browser"),
        ("/keys", "create an API key for an agent"),
        ("/logout all", "sign out every device"),
    ] {
        println!(
            "  {}  {}",
            style(format!("{ex:<20}")).cyan(),
            style(what).dim()
        );
    }
    println!();
    println!(
        "{}",
        style("Type / alone to pick a command from a menu.").dim()
    );
    println!(
        "{}",
        style("/help <command> explains one, e.g. /help web.").dim()
    );
}

/// Menu of every command; returns the chosen name.
pub(super) fn pick_command(theme: &ColorfulTheme) -> Result<Option<String>> {
    let items: Vec<String> = COMMANDS
        .iter()
        .map(|c| format!("{:<11} {}", c.name, c.short))
        .collect();
    Ok(Select::with_theme(theme)
        .with_prompt("Pick a command (Esc to cancel)")
        .items(&items)
        .default(0)
        .max_length(12)
        .interact_opt()?
        .map(|i| COMMANDS[i].name.to_string()))
}
