# Webhooks

A webhook makes Memora tell another program that something happened: your phone rings, a message lands in
a chat, an automation starts. Memora is the sender. The receiver is an address you give it, and Memora sends a
`POST` with JSON there.

You say **which events** go out, **to which address**, and **with which header or key**. The receiver checks the
same header or key.

## Make one

In the web app: **Webhooks → New webhook**. In a terminal on the server: `memora-cli`, then `/webhooks`. Only the
signed-in owner can do it; no agent and no API key can see or change a webhook.

1. **App.** Pick where messages should go. Memora knows the usual chat, push and automation apps, and **Any app**
   takes everything else that has an address.
2. **Name and address.** A name, a note to yourself, and only the parts of the address that differ for you, such as
   a token or the ID of a chat. Each part says where to find it and is checked as you type, and the finished address
   is shown below. A whole address pasted into one of the fields fills in all of them.
3. **Events.** Tick a whole category or open it and pick single events. Then whose doings count: you, agents (all,
   only some, or all but some) and changes from outside Memora, such as files a sync app puts in the notes folder.
   Folders narrow it further.
4. **Message.** How many is always said. The name, folder, link, who did it, the beginning of the note and the reason
   are each sent only when you tick them. It goes out at once, or as a summary of everything that happened in so many
   minutes. The page shows the message as it will look, and the JSON itself.
5. Save, then **Send a test**. When the test arrives, **Turn on**. It cannot be turned on before.

Links in messages start with this server's public address, `MEMORA_BASE_URL`. Without one, messages carry no link.
Opened on a device that is signed out, a link goes to the sign-in page and then on to the page it was for.

## Chat and push apps

These read fields of their own and may refuse what they do not know, so Memora writes the message the way the app you
picked expects it: the words, and a link where the app has a place for one. Nothing else is sent to them.

- An app that hands out a **ready-made address** needs only that. The address is the password: whoever has it can write
  to that channel.
- An app with a **bot, a token or a topic** asks for those parts. A long random topic is as good as a password; a short
  one can be guessed.
- A **gateway of your own**, such as one for a messenger, asks for its address, whom to write to and its key. The key
  goes along as a header and is stored encrypted, as everything else.

A note called `@everyone` calls nobody.

## Automations

These take any JSON, so they get [all of it](#what-is-sent) and you pick from it: `message` is the message in words,
`data.events[0].items[0].title` the first name.

To let nobody else start your automation, have it check a header: choose a name and a long random value there, and add
the same two under **Headers of your own**. When they are not the same, it refuses, and Memora shows *the server
refused: check the token and the headers*.

## Your own program

Any address that takes a `POST` with JSON and answers `2xx` within 10 seconds. Answer first and do slow work
afterwards. To be sure that a message is from your Memora, check its signature with the webhook's key
(**Show key and address** on its page). Memora signs as [Standard Webhooks](https://www.standardwebhooks.com)
describes, so their ready-made libraries work. By hand, in Python:

```python
import base64, hashlib, hmac, time

def is_from_memora(key: str, headers, body: bytes) -> bool:
    """`key` is whsec_…, `body` the raw bytes as they came."""
    sent_at = headers["webhook-timestamp"]
    if abs(time.time() - int(sent_at)) > 300:
        return False  # an old message sent again
    signed = f"{headers['webhook-id']}.{sent_at}.".encode() + body
    secret = base64.b64decode(key.removeprefix("whsec_"))
    mine = "v1," + base64.b64encode(hmac.new(secret, signed, hashlib.sha256).digest()).decode()
    return any(hmac.compare_digest(mine, s) for s in headers["webhook-signature"].split())
```

`webhook-id` stays the same when Memora tries a message again, so keep the last ones to skip doubles.

## What is sent

An automation, a program of yours and **Any app** get this:

```json
{
  "type": "note.created",
  "timestamp": "2027-01-02T08:15:04Z",
  "title": "Memora",
  "message": "New note: Shopping list\nInbox · Claude\nhttps://memora.example.com/node/Inbox/Shopping%20list.md",
  "text": "the same as message",
  "content": "the same as message",
  "allowed_mentions": { "parse": [] },
  "data": {
    "count": 1,
    "from": "2027-01-02T08:15:02Z",
    "until": "2027-01-02T08:15:02Z",
    "events": [
      {
        "type": "note.created",
        "category": "notes",
        "count": 1,
        "more": 0,
        "items": [
          {
            "title": "Shopping list",
            "folder": "Inbox",
            "link": "https://memora.example.com/node/Inbox/Shopping%20list.md",
            "by": "Claude",
            "at": "2027-01-02T08:15:02Z"
          }
        ]
      }
    ]
  }
}
```

| Field | What it is |
|---|---|
| `type` | The event, `summary` when a message covers several kinds, or `test`. |
| `message` | All of it in words, up to 1,900 characters. `text` and `content` repeat it for apps that read only a field of that name. |
| `data.count` | How many things happened, `from` the first `until` the last. |
| `data.events[]` | One entry for each kind of event, with its `count`. |
| `items[]` | Up to 100 things in one message; `more` is how many are left out. Empty when the webhook may say nothing but how many. |

An item has only the fields you allowed: `title` (for a card also `board`), `folder` (after a move also
`from`), `link`, `by`, `text` (up to 1,000 characters) and `reason`. Program with a field missing in mind.

Headers that come along:

| Header | What it is |
|---|---|
| `webhook-id` | The message's own id, the same for every try. |
| `webhook-timestamp` | When this try was sent, unix seconds. |
| `webhook-signature` | `v1,<base64>`; two of them, with a space between, while an old key still signs along. |
| `Authorization` | `Bearer <token>`, when an access token is set. |
| yours | The headers you added. |
| `Template`, `Title`, `Message`, `Click` | For push servers that build the notification from headers; others pass them by. |

**At once** sends a message for each kind of event, about two seconds after it happened, so a note that is
made and then written is one new note. A **summary** gathers everything for the minutes you set, starting with
the first thing that happens, and is one message. When nothing happened, nothing is sent. What waits for a
summary survives a restart of the server.

## Events

| Category | Events |
|---|---|
| Notes | `note.created`, `note.edited`, `note.moved`, `note.deleted` |
| Folders | `folder.created`, `folder.moved`, `folder.deleted` |
| Boards | `card.added`, `card.moved`, `card.done`, `card.edited`, `card.removed` |
| Images | `image.added`, `image.deleted` |
| Approvals | `approval.waiting`, `approval.approved`, `approval.rejected` |
| Mnemo | `mnemo.replied`, `mnemo.asked`, `mnemo.failed`, `schedule.done`, `schedule.failed` |
| Agents | `agent.added`, `agent.connected`, `agent.changed`, `agent.removed`, `agent.refused`, `tool.switched` |
| Sign-in and security | `signin.ok`, `signin.failed`, `signin.blocked`, `account.changed`, `access.changed`, `privacy.changed`, `webhook.changed` |
| Backups | `backup.done`, `backup.failed`, `backup.downloaded`, `backup.deleted`, `backup.restored` |
| Server | `server.started`, `settings.changed`, `storage.low`, `update.available` |

Changes from outside Memora cover notes and the cards on boards. A file is told once it stopped changing, so
15 to 30 seconds after it arrived; a sync that drops a hundred files is one message with `count: 100`.

## Headers, tokens and the key

Three ways for a receiver to know that it is you. Use the one it supports; they can be combined.

| | Where | What it does |
|---|---|---|
| **Headers of your own** | Up to 10 names and values, such as `X-Api-Key` | A password that goes along each time. Simple, and what most automations can check. |
| **Access token** | Sent as `Authorization: Bearer …` | The same, in the usual place. |
| **The key** (`whsec_…`) | Every webhook has one; it signs each message | Proves that nobody changed or repeated the message, and is never sent itself. |

The receiver does the refusing: when it does not check a header, it takes messages without it as well.

On a webhook's page:

- **New key** makes another one. The old one ends at once, or signs along for a day or a week, so the receiver
  can change over without missing a message.
- **Pause** stops it for now. What happens meanwhile is not sent later.
- **Revoke** ends it for good and erases its key, address, token and headers. Its history stays.
- **Delete** removes it with its history.
- An **end date** stops it by itself.

A new address at another server starts as a test again and never gets the old token or headers.

## For an AI agent that sets this up

An agent cannot make a webhook in Memora: that takes the signed-in owner. It can prepare the receiver and tell the owner
what to enter:

1. Ask which app the messages should go to, and read that app's own documentation on incoming webhooks or bots.
2. Make the bot, channel webhook, topic or automation there, or guide the owner through it. Never write a token, key or
   address into a note, a log or a chat that others read.
3. Try it with a `POST` of the smallest message the app takes, and make sure that it arrives.
4. Tell the owner to open **Webhooks → New webhook** in Memora, pick the app, fill in the parts, tick the events, save,
   press **Send a test** and then **Turn on**.

To put a program of your own in between, let the owner pick **Any app**, take a `POST` with JSON, check the header or the
signature as above, answer `200` at once, and pass `message` on.

## When a message does not arrive

The history on the webhook's page says what the receiver answered.

| It says | What to do |
|---|---|
| the server refused: check the token and the headers | The receiver answered 401 or 403. Compare names and values on both sides. |
| the server knows no such address | 404. A part of the address is wrong, or the automation is off. |
| the server answered 400 | It did not understand the message. Was the right app picked? |
| the bot token is wrong, the chat was not found and the like | For an app it knows, Memora says which part to look at. |
| the server sends requests on to another address | Enter the address it leads to. Memora follows no redirect. |
| no connection | The server is off. When its certificate is the reason it says so: trust it in **Settings → Certificates**, or with **Trust it** below the address. |
| this address is inside your own network | Type the sentence it asks for, once you are sure it is the machine you mean. |

Memora tries a message three times, after 10 and 60 seconds; an answer of 400 to 428 is final. After five
messages in a row that did not arrive the webhook is paused, and says why.

## What Memora does to keep it safe

- Only the signed-in owner makes, reads or changes a webhook, and the key is shown again only with the
  password. Every change is in the activity log, and `webhook.changed` can tell you on another webhook.
- The address, key, token and headers are stored encrypted. They are in a backup only when it is locked
  with a password.
- What you did not allow is never sent. A note with a privacy rule is counted and never named, also when the
  rule is newer than the event.
- `https://` is required on the internet. An address in your own network takes a typed yes that holds for that
  machine and its neighbours. Link-local addresses and the metadata services of clouds are never reached.
- The address is looked up and checked again before every try, the connection goes to exactly what was
  checked, and redirects are not followed. What the receiver answers is not kept.
- Names that would break a request, lead it elsewhere or fake its signature (`Host`, `Content-Length`,
  `Webhook-Signature` and the like) are refused as headers, and so are line breaks in values.
