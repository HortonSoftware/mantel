# Discord

The call you are in, as a pill: where you are, who talks, since when, and buttons to mute, deafen and hang up. A click opens the people in the call, with how loud you hear each, and a page for microphone and speakers. Without a call there is only a line in the menu of the bar.

It talks to the Discord program on this computer, over the local interface that Discord documents, with a Discord application of your own.

## Whether Discord allows it

**Discord may refuse, and nobody can know before trying.** Its pages, read on 27 December 2026, say two things:

- [RPC](https://docs.discord.com/developers/topics/rpc): "We currently do not allow access to RPC for unapproved apps without being on the game's list of testers." An application has 50 places for testers, meant for development.
- [OAuth2](https://docs.discord.com/developers/topics/oauth2): `rpc`, `rpc.voice.read` and `rpc.voice.write` are "only available to approved partners", and asking for them without approval "may cause errors".

So an application that only you use, with yourself as a tester, takes the way that Discord describes for applications without approval. Neither page says that this is meant for good, or whether the owner counts as a tester without being on the list. If Discord says no, Mantel says so and stops; there is no way around it in here. The [terms for developers](https://support-dev.discord.com/hc/en-us/articles/8562894815383-Discord-Developer-Terms-of-Service) ask that an application is used as documented, that its secret is not in open source, and that it does not get around limits.

## Set up

1. Discord has to be open and signed in.
2. In the menu of the bar click *Set up Discord*, then *Applications*. The browser opens <https://discord.com/developers/applications>. Make an application there; its name is what Discord will show you.
3. On its page **OAuth2**: copy the client ID. Click **Reset Secret** and copy the client secret. Both go into the window of Mantel.
4. On the same page under **Redirects**: *Copy redirect* in Mantel, **Add Redirect**, paste, save. It is `http://127.0.0.1`; nothing ever goes there.
5. If there is a page **App Testers**, add your own account there and accept the invitation.
6. Click *Sign in* in Mantel, then **Authorize** in Discord.

| It says | Do this |
| --- | --- |
| *The application needs the redirect* | Step 4, and save |
| *Discord does not let this application see calls* | Step 5. If you are a tester already, Discord does not allow it, and nothing here can change that |
| *Discord does not know this client ID and secret* | Step 3 once more |
| *Discord has ended the sign-in* | *Sign in* once more. The secret can stay empty |

*Sign out* is in the same window. It withdraws the permission at Discord and deletes it here.

## Good to know

- **Discord takes changes back.** By its documentation, voice settings that a program has changed are locked for other programs, and go back to what they were when that program leaves. So **if you mute yourself with the pill and Mantel ends, Discord may turn your microphone on again.** The same goes for volumes and devices.
- **It also brings them back.** By the same documentation, Discord goes to the settings that a program had chosen when that program connects again. So if you unmute with the pill, Mantel ends, and you mute in Discord, **your microphone may be on again once Mantel is back**. The pill shows it. By itself Mantel changes nothing: only a click or a shortcut does.
- If a server mutes or deafens you, the sign at the front of the pill shows it. Your own buttons cannot change that.
- With two versions of Discord open, only the first is seen.
- The time is there only if Mantel saw you join. Discord does not say since when a call has been going on.
- *Unmute* while you are deafened takes both back, as in Discord.
- Shortcuts for mute, deafen and hanging up have no keys until you choose them in the settings.
- Discord run as administrator is not found.

## What it keeps

In its folder, protected by Windows for your user: `client.dat` (client ID and secret) and `account.dat` (the permission). Names, channels and who talks are only in memory. There is no log. Messages are never asked for, although the permission `rpc` reaches further than calls.

## How it works

- One pipe, `\\.\pipe\discord-ipc-0` to `-9`, and only one of the same Windows user. A program that runs as you could take the name before Discord does and would then be given the permission, though never the client secret. All else is told by Discord: nothing is asked again and again during a call.
- **Finding Discord.** It does not announce itself. While it is not there, Mantel tries the ten names every 20 seconds, and only if you are signed in. Windows can report new pipes, but on a computer in use that came about a hundred times a second, which costs more than it saves. After trouble with a Discord that is there the pause doubles, up to 5 minutes. That it ends is heard at once.
- **Who talks** is only listened to while the pill or its panel is in sight. A name stays for 1.2 seconds after the last word.
- **Tokens** last a week. A new one is fetched when Mantel meets Discord and less than an hour is left, or when Discord refuses the old one.
- Leaving is the only thing that is done with channels: Mantel never makes you join one.

## Other ways that were looked at

| Way | Why not |
| --- | --- |
| [Shortcuts in Discord](https://support.discord.com/hc/en-us/articles/217083547) | Mute and deafen only. No hanging up, and nothing comes back: not that there is a call, nor whether you are muted. Mantel would have to press keys for you |
| Audio sessions of Windows | They show that Discord uses the microphone and how loud it is. No channel, no names, and muting there is not seen by the others in the call |
| Media controls of Windows | For what plays, not for calls |
| UI Automation of the window | Would depend on every word and place in Discord's window, and on the window being there. Nothing in Discord's documentation offers it |
| [Social SDK](https://docs.discord.com/developers/discord-social-sdk/core-concepts/communication-features) | Calls that a game makes itself, not the one in Discord |
| Bots | See who is in a channel of a server they were invited to. No conversations between friends, and they cannot mute you in Discord as you would |
| Acting as your account with its token, reading Discord's files, changing the program | [Forbidden](https://support.discord.com/hc/en-us/articles/115002192352), and can cost the account |

## Tests

`cargo test -p mantel-discord` runs against a made-up Discord on a pipe with a name of its own, which follows the documentation. The real one is never looked for. With `MANTEL_PICTURES` set to a folder, pictures of the window are kept there, and `items-*.json` for `mantel --render module out.png items=<file>`.
