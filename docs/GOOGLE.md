# Google

Calendar, Tasks and Gmail through your own Google project. Only the Google account that made the project can sign in with it.

## Set up

1. Click *Set up* in the Google panel, then *Create a project*. The browser opens
   <https://console.cloud.google.com/auth/overview/personal>. Sign in there with the account whose mail and calendar you want.
2. Choose a project, or leave the name of the new one as it is. The choice of Personal mode cannot be taken back for that project,
   so do not take one that you use for something else.
3. Application type: **Desktop app**. Leave the box about AI agents empty.
4. Accept the terms and click **Continue**.
5. *OAuth client created* shows the client ID and the client secret. Google shows the secret only this once. Copy both, or click the
   download and copy the text of the file: pasted into either field in Mantel it fills both.
6. Google does not switch on the APIs of the calendar, the tasks and Gmail by itself. *Switch on* in the panel opens the page for those that
   are missing once you have signed in. Or open [this page](https://console.cloud.google.com/flows/enableapi?apiid=calendar-json.googleapis.com,tasks.googleapis.com,gmail.googleapis.com),
   choose the same project, and confirm.
7. Click **Sign in** in Mantel, choose the same account, and leave all boxes ticked. A box that you clear leaves out that part.

## The panel

- **Inbox.** The 40 newest conversations, unread ones strong. *Older* brings 40 more, up to 200, until the panel is closed.
  It looks through the 2,500 newest mails; what lies further back is in Gmail.
- **A mail** opens in the place of the inbox when you click it, and is marked as read. The newest mail of the conversation is unfolded;
  a click unfolds the others. Of a long one the 20 newest are there, and 60,000 characters at once; the rest, attachments and answering
  are in Gmail. A notice about a mail opens Gmail.
  - Plain writing is shown as text of the bar. A mail with looks of its own (tables, pictures, colours, sizes) is a page as its sender
    made it, up to 2 MB and 60,000 tags. That is one at a time, the last one that you unfolded; the others are text.
  - Its pictures are there at once, also those from the web. From these the sender learns when you read the mail and your internet
    address. Those of one point, which are only there for that, are never fetched.
  - With the setting *Load pictures in emails* off, pictures from the web wait for *Show pictures*, which fetches them for this mail until
    it is closed. The switch that is then below the mail does the same for later mails with that address, and takes it back. Anybody can
    write a false sender into a mail, so this is for comfort and protects nobody.
- **Today.** What is still on today or *Nothing planned*, and the tasks, by list if there are several. Tick them in the box, click one to write its title
  anew, to give it a day or to delete it. What you ticked stays until the panel is closed, so a wrong click can be taken back.

An event that you write in the calendar of the bar goes to Google. Before the calendar has been read for the first time, the bar says that
it is not here yet, and what you wrote stays in the field. Without *Calendar* the bar keeps its own events.

## When something is wrong

| It says | Do this |
| --- | --- |
| *Google has ended the sign-in* | Sign in again. Changes that were still on their way are kept for the same account. It happens when you withdraw the access, sometimes with a new password, and after six months without use. |
| *Google does not know the client ID and secret* | *Set up*, and enter them once more. The secret is lost: open the client under [Clients](https://console.cloud.google.com/auth/clients), add another secret, then delete the old one. |
| *… is not switched on in your Google project* | *Switch on*. It can take a few minutes; Mantel looks every 20 seconds for the next five while the panel is open, and then within the hour. |
| *… was not allowed* | *Sign in again*, and leave the box ticked. |
| The browser says that the client is for another user | You are signed in there with another account than the one that made the project. |

An account of a company or school may not be allowed to do this. That is up to its administrator.

## Sign out

*Sign out* withdraws the access at Google and deletes the sign-in and all that is kept, also changes that Google has not got yet. The
client ID and secret stay for the next time; `sign_out` with `{"client": true}` deletes them, too. To be rid of all of it, also delete the project in the
Google console.

If Google could not be told, `sign_out` once more tries it again until Mantel ends. The access can also be removed at
<https://myaccount.google.com/connections>.

## What it may do and what it keeps

| Permission | For |
| --- | --- |
| `calendar.events` | seeing and changing events |
| `calendar.calendarlist.readonly` | which calendars there are, and their usual reminders |
| `tasks` | seeing and changing tasks |
| `gmail.modify` | seeing mail, marking it read, archiving. It would also allow sending; Mantel has no code for that. |

On the disk, each protected by Windows for your user: `client.dat` (client ID and secret), `account.dat` (the sign-in), and `state.dat`:
the address of the account, how far the mail was heard, the ids of mails with a notice and of dismissed reminders, and changes that
Google has not confirmed. The addresses of senders whose pictures are always shown are in there as well, the last 1,000.
Mails, events and tasks are only in memory, and the text, page and pictures of a mail only while it is open in the panel. There is
no log.

## How it works

- **How often it asks.** Every 30 seconds while the panel is open, every 2 minutes while something of it is visible, every 15 minutes
  otherwise, each time a little earlier or later. Not at all when nobody is signed in or Windows says that there is no internet. When
  Google asks for a pause it gets it, whatever is clicked.
- **Hearing what is different.** Calendar: `syncToken`; 410 leads to a full look. Tasks: `updatedMin`, with deleted and hidden ones.
  Gmail: `history.list`; 404 leads to a full look. The calendar is known from the first day of last month to about
  100 days ahead, with a full look once a week. Other months are asked for when somebody looks at them, and forgotten again.
- **The inbox** is two lists, of all and of the unread mails, 500 at a time and up to five times that if long conversations fill them, for 5 units each of the 6,000 that Gmail gives a person in a minute. The
  sender, subject and first words cost 20 and are fetched once, for the newest mail of each conversation. The number beside a sender
  counts the mails that are in the inbox, without your own answers. Opening a conversation costs 120.
- **Opening a mail** has a thread of its own, so it does not wait for a look that is under way.
- **A page** goes to the bar in pieces when the bar asks for it, only for the conversation that is open. What Gmail keeps apart from the mail
  is fetched then, up to six things at a time, and nothing more once the mail is closed. A picture has at most 8 MB and all of a mail 25 MB; its first bytes have to be those of a PNG, JPEG, GIF or WebP.
- **Pictures from the web** are fetched by the module and never by the page. Up to six at a time, and they hold up nothing of Gmail. It only asks for addresses that the HTML of the open mail has for
  a picture. Links, fonts and pictures of one point are not among them.
- **Changes made here** show at once. Each is written down before it is sent. If the answer is lost, Google is asked whether it was
  done, and only if not it is sent again, five times at most. A new event has an id from here, so it cannot come twice. A new task cannot
  have one; it is found by its name and day among those that were not there before, for which Google is asked just before it is
  sent. Of two new tasks with the same name the second waits for the first.
- **Undone elsewhere while the answer was lost.** That stays. Gmail tells it by its history. For tasks and events nobody can tell it
  from another change, so it is not sent again and a notice says so.
- **Archiving** takes the conversation as it was shown. A reply that came since stays in the inbox.
- **Reminders** have a thread of their own and do not wait for answers of Google.
- **Changed on both sides.** Different fields: both stay. The same time or title of an event: Google's stays, and a notice says so. The
  same field of a task: the last one wins, for Google offers nothing better there.
- **Events with guests** are not changed from here, for that would concern others. If guests came after the last look, a notice says so.
- **Tasks have no time.** Google throws it away, so there are no reminders for them.
- **Dismissing a mail notice** only hides it. *Mark read* is a button of its own. What is read elsewhere loses its notice at the next
  look.

## Checked against

The pages of Google, read on 26 December 2026:
[sign-in for desktop programs](https://developers.google.com/identity/protocols/oauth2/native-app),
[Personal mode](https://support.google.com/cloud/answer/15544987),
[Calendar sync](https://developers.google.com/workspace/calendar/api/guides/sync) and
[quota](https://developers.google.com/workspace/calendar/api/guides/quota),
[Tasks](https://developers.google.com/workspace/tasks/reference/rest/v1/tasks/list),
[Gmail sync](https://developers.google.com/workspace/gmail/api/guides/sync) and
[quota](https://developers.google.com/workspace/gmail/api/reference/quota).

Seen with a real account on 27 December 2026: Personal mode does not switch on the APIs. They have to be switched on once, see step 6.

Still to be seen with a real account, because these pages do not say: whether the pages that a click on a mail opens are the right ones.
