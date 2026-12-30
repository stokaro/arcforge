# Decision: New Archive as an assistant with pages

Status: decided, 2026-12-26
([#1124](https://github.com/stokaro/arcforge/issues/1124)). Replaces the
review and options alerts of #502. The [short form](#the-short-form) was
decided on 2026-12-27
([#1165](https://github.com/stokaro/arcforge/issues/1165)). Its types and its
sentence about other choices are in the code, no system draws it yet.

## What was wrong

New Archive was a chain of alerts. The first one with real content was a
review in technical text ("Disk mode 1644 · ZIP mode 0644") over three stacked
buttons. Every other choice was behind **Options…**, one alert after the
other, two or three buttons at a time. A person who did not know that parts
exist only for RAR could not find out. An alert is for one short question,
and a new archive has six.

## The window

One window with six pages. Each page has one question in plain words and only
the controls that answer it. A list at the side shows the steps, and under
each name what was chosen there.

| Step | Question | State in the list |
| --- | --- | --- |
| Files | What goes into the archive? | Nothing yet · 12 files, 48 MB · Reading… |
| Purpose | What is the archive for? | ZIP · 7z · RAR 5 · TAR, Zstandard |
| Compression | Fast or small? | Normal · Fastest · No compression |
| Protection | Does it need a password? | No password · Password · Password, names hidden |
| Parts | One file, or several parts? | One file · Parts of 100 MB |
| Save | Where does it go? | Desktop · Choose a folder |

**Create** works on every page as soon as there is something to pack and a
place for it. The place is the folder of the first item, as Finder and
Explorer do it. So someone who drops files and wants a ZIP finds the first
page filled in and Create on: one click ends it. Someone who wants to see
everything presses Continue five times. When the name is taken, the question
comes at that moment, with the next free name as its answer. With items that
cannot be packed, the button is **Create Anyway**.

### Buttons and keys

| Key | Does |
| --- | --- |
| Return | Continue, on the last page Create |
| Command-Return, Ctrl+Enter | Create on every archive page. On Mac, Command-Return in Save as Preset saves the preset. |
| Escape | Cancel |
| Tab | Every control |
| Arrow keys, in the list of steps | Another page |
| Alt with a letter, on Windows | A button or a control of the page |
| Return, in the name of a preset | Save Preset |
| Delete, in the list of files | Remove the item |

On Linux, where ArcForge draws the window, Tab goes over the page, then the
buttons as they stand, then the list of steps. The keyboard starts in the first
field of a page, on Files in the list. Return presses a button that has the
keyboard, and goes on from anything else, also from a radio button.

The buttons are Cancel, Back, Continue and Create. Windows and Linux say
**Next** where macOS says **Continue**, as their own assistants do.

### Files

A table with name, size and kind of the chosen items. **Add Files…**, **Add
Folders…** and **Remove** are under it, and files can be dropped on the
window. Over the list are three views: **Chosen**, **All Contents**, and
**Left Out** with the number of items that will not be packed, each with the
reason. The path, the time and the permissions of a file are in the text
field under the list, for the selected row only.

A file that this user may not read is in **Left Out** as soon as the files are
read, on macOS and Linux. Windows, a lock or a server can refuse a file only
when it is read. Then the attempt fails, the list names the file, and **Create
Anyway** leaves it out. The archive window says which files are not in the
archive, also those that are missing.

A disclosure, **Leave files out**, holds the saved filters and the switch for
what Git ignores. Without files the page also offers **Start Empty**, for an
archive that is filled later.

The lists show the first 1,000 rows and say how many there are. The archive
gets all of them. A longer list has a search field over it, which looks in all
rows, so that any item can be found and removed. The worker makes the lists,
and a thread of its own answers the search.

### Purpose

| Choice | The line under it |
| --- | --- |
| Send it to anyone | ZIP. Every computer and phone opens it. |
| As small as possible | 7z. Packs tighter than ZIP. Opening it needs ArcForge, 7-Zip or a similar program. |
| A backup that can be repaired | RAR with recovery data. A damaged copy can be repaired. |
| For Linux and servers | TAR with Zstandard. Keeps permissions and links. |
| I choose the format myself | Shows every format that ArcForge writes. |

The line names the format and says why. A purpose sets every value that nobody
chose in this window: the normal level, 5% recovery data for the third, and no
limits for the dictionary, the blocks or the threads. What a person chose here
stays, so 10% recovery data is there again after a look at another purpose.
What a purpose is named for comes from it in any case: the second has the
smallest level, solid blocks and no limits. What the last archive had counts
only for the fifth choice, which goes on with the values on screen. So New
Archive starts with a purpose only when the last archive had just the values of
that purpose. The password, the parts and the files stay too. The fourth has
one more control, **Compressed with**, for
Zstandard or gzip. The fifth opens the list of formats, each with one line.
A format for a single file is in the list also when there are more files, and
says that it is not for them.

A **Preset** pop-up is on this page when there are presets. A preset can name
a folder and a password in the system's store. Both are looked up when it is
chosen, and Create waits for them. When the folder is not there, Save names it
and Create is off until another one is chosen. The archive never goes beside
the files instead.

In the free [level](levels.md) the second choice is TAR with XZ, and the third is
not there. It has no pages Protection and Parts: passwords, parts and recovery
data are not in it, and nothing says that they could be bought.

### Compression

One slider from **Faster** to **Smaller**, with a stop for each level of the
format. The name of the stop is beside it: No compression, Fastest, Normal,
Smallest, and "Level 7" for one between them. **Advanced** holds the settings
that only some people know: ZIP64 and the write limits of a ZIP, the version
and solid mode of a RAR, solid blocks, dictionary, threads and the processor
of a self-extracting 7z, the header format of a TAR. The last line there says
what the format keeps of a file besides its contents. The summary on the last
page names what is lost only when the files have it. Finding that out takes
longer than the plan of many files, so nothing waits for it: the sentence comes
when it is known, and after Create the archive window says it.

### Protection

| Choice | The line under it |
| --- | --- |
| No password | Anyone who has the archive can open it. |
| A password for the files | The names of the files stay readable. |
| A password for the files and their names | Without the password nobody sees what is inside. |

The fields for the password and its repetition, **Suggest**, **Show Password**
and the line that says whether both are the same are on the page. The check
box that remembers the password in the system's store is under them, off by
default.

### Parts

| Choice | The line under it |
| --- | --- |
| One file | The easiest to copy and to open. |
| Several parts | For mail, or for a disk that does not take the whole archive. |

With parts, **Size of a part** offers a size for mail, the usual disks, FAT32
and an own size. The line under it says how many parts there will be at most,
and their names. A ZIP has **Kind of parts** too: the parts of the format
(`.z01`), or one file cut into numbered pieces (`.zip.001`). With one archive
for each item, every archive that is larger than the size is in parts.
For a single ZIP on Mac, Parts and Save name the file to open. Use the
last file of a native set and the first of a numbered set, even when
there is only one piece. A custom size that cannot be parsed removes
the previous estimate from Save.
**If the Archive Gets Damaged** has the recovery data and the spare parts of a
RAR.

### Save

**Name**, **Folder**, **One archive for each item**, then under **Afterward**
what happens to the files, whether the file manager shows the archive and
whether a notification comes. A name that no file can have is refused on the
page, also when only the names of the parts would be too long. With one archive
for each item all names are looked at before the first one is written. When
some are taken there is one question for all of them, "3 names are taken.",
with **Use Free Names** or Cancel. Nothing is replaced. The preset can have a
pattern for names. When that gives no name that a file can have, or the same
name twice, the page says why and proposes the usual names. **Summary** says all
of it in sentences, also what happens to the packed files afterward, and that a
password is still missing. **Save as Preset…** keeps the choices.

On Mac, Save as Preset asks for a name in the same sheet. Return and
Command-Return save the preset and return to Save. Cancel, Escape and
Command-W return to the same draft without saving. The sheet declines
Finder drops while it asks for the name. A preset omits the input list,
asks again for any required password, and includes the destination only
when the user selects it. Read-only settings leave the question open
with an explanation. None of these actions creates an archive.

A WIM in parts is one file before it is cut. Its disk needs room for that
file and one part, and FAT32 takes no file over 4 GiB. When the place cannot
do it, the page says so under the folder as soon as both are known, not only
after Create.

## The short form

Most people have some files and want an archive. They do not want to go
through six pages. So New Archive opens as one page, and the six pages are one
button away. Two actions make an archive: open New Archive, press Create.

| Row | Control | When |
| --- | --- | --- |
| "4 items, 38.2 MB", and under it the names | `Disclosure`. Open, it shows the table of the Files page with its buttons. | Always. It is open at once when nothing is chosen. |
| Preset | `Choice` | Only when somebody has made one |
| Name | `Text`, the keyboard starts here with the whole name selected | Always |
| Folder | `Choice`, as on the Save page | Always |
| What is the archive for? | `Choice`, and under it the line of the chosen purpose | Always |
| Password | `Toggle` | Always, off |
| The two password fields | `NewPassword` | Only when the password is on |
| "Also set: parts of 25 MB." | `Note` with the button **Show** | Only when something is chosen that this page does not show |

The buttons are **More options**, **Create** and **Cancel**. Return presses
Create from every row. **Fewer options** leads back from the pages. A window
opens in the short form each time. A setting, off by default, opens the pages
instead.

### One draft

The short form is a part of the assistant and not a window of its own:
`Assistant::brief` in `crates/form`. Both forms write into the same draft with
the same keys for the rows, so nothing is copied on the way there and back. Two
rows have another control than on the pages. The purpose is a `Choice` there
and a `Radio` on its page, with the same options in the same order. The
password is a `Toggle`, and on its page a `Radio` that can also hide the names.
Turning the password off and on again keeps that choice.

`FormEvent::Detail` opens the pages or the short form. It changes no answer.
**I choose the format myself** opens the Purpose page. While that is the chosen
purpose, the line under it names the format in the words of the list of steps.

### No choice acts without a word

A preset, the last archive or the pages can have set something that the short
form does not show. `NewArchive::elsewhere` compares the draft with its
purpose and says the difference in one sentence, with the page of the first
one for **Show**: "Also set: fastest compression and parts of 100 MB. Afterward
the packed files go to the Trash." A choice that the format cannot use is in it
too.

The function takes the draft apart without `..`, and so does the one for what
happens afterward. A new option does not compile until somebody decides whether
the short form shows it.

The notice has a **Show** button that opens the corresponding step.
AppKit posts an accessibility announcement when the notice changes. The
Windows form updates its status control and sends a live-region change.
The Linux form exposes a polite status through AccessKit. The native tests
check the controls. Spoken output needs a separate screen reader pass.

### Navigation

The visible form owns the rows used for lookup. No hidden control can
answer for a row that also exists on the other form. Return creates the
archive from the short form. More Options opens the steps. Fewer Options
takes the place of Back on the first step and follows the choices on the
other steps. The setting in Saving applies to the next window.

AppKit uses one window with and without a sidebar. Windows uses native
controls, and Linux uses the existing desktop form renderer. Each platform
starts on the name if the current output uses a single editable name.
The purpose choices use the same level checks as the steps.

### Extract

The first sheet offers the destination, placement and folder name. Extract
uses the destination’s usual permissions and timestamps. More Options
reveals selection scope, folder layout, existing file and folder policies
and limits. Continue opens the existing metadata review. An explicit preset
answer takes precedence and an archive with Mac metadata can still require
a decision. An unresolved collision still stops extraction for a choice.

The native forms share the same draft as the drawn form. Changing the
destination preserves the disclosure state. Starting a new extraction
collapses the options and clears any remembered replacement choice.
The collapsed form summarizes nondefault options. Presets carry filters
and post-extraction actions as before.

## When the archive is there and not open

An archive in parts gets its names first and is opened after that. The status
says **The archive was created. Opening it…**, without a percentage, because
the counts start again with each step. Cancel ends only the opening. Then, or
when the opening fails, an alert names the file that opens the archive, says
why it is not open and offers to show it in the file manager. The window does
not come back, because there is nothing left to correct. After Cancel no action
runs, so the packed files stay, and the alert says that too. After a failure
the actions run and say themselves which files stay and why.

## What is not possible

A choice that the format does not have stays on its page, turned off, with a
sentence that says so and a button that is a way out: "TAR has no password.
ZIP, 7z and RAR have one." with **Use ZIP**. The button changes the format and
nothing else.

A change of the format keeps what the new one has too. The compression keeps
its meaning, not its number: Normal stays Normal, and the smallest stays the
smallest. What does not fit is kept and not used, and the Purpose page and
the summary name it: "ZIP has no recovery data. This choice is not used."
Only what a person chose is named, not what came with a purpose or with the last
archive.
Back at RAR it is used again. A password is not dropped in silence.
It stays, Create is off, and the Protection page asks for a format that has
one or for **No password**.

## What is remembered

The format, its compression settings and the last chosen folder. Not a
password, and not what belongs to one archive: its name, parts, filter and
what follows. A person who made one set of parts for mail does not expect the
next archive in parts. A default preset wins over what is remembered. The
remembered folder is in the list of folders, but the folder of the files stays
the default.

## Where the password is

The model of a form never holds a password. The fields belong to the system
(`NSSecureTextField`, an edit control with `ES_PASSWORD`), as in the prompt
before. The window reports only that the fields are empty, that they differ,
or, once both are the same, their text in a type that is wiped when it is
dropped and that prints nothing. The workspace turns it into the password of
the new archive at once, and keeps the text until New Archive closes. When the
writing fails, the window opens again and its fields ask the workspace for it,
so that they show what the archive would get.

On Linux ArcForge draws the window itself, and it draws no password field:
egui keeps the text, its undo history and the layout of each line in ordinary
memory. So the page has **Set Password…**, which opens the same secure prompt
of GTK, KDialog or zenity as before, and says whether a password is set.

## What each system does

| | macOS | Windows | Linux |
| --- | --- | --- | --- |
| Window | A sheet on the archive window, as Xcode's assistant for a new project; without an archive window a window of its own | A dialog over the archive window | A window of its own that ArcForge draws; the archive window waits |
| Steps | Source list with the state as a second line | List view with the state as a second line | Drawn list, a list of tabs for a screen reader |
| Buttons | Cancel at the left, Back, Continue, Create at the right | Back, Next, Create, Cancel at the right | Cancel at the left, Back, Next, Create at the right |
| Capitals of buttons, headings and the title | Title case | Sentence case | Title case |
| Capitals of labels | Sentence case | Sentence case | Sentence case |
| Password | On the page | On the page | Secure prompt of the desktop |

The new archive belongs to the window where it was started and replaces what
is open there, so that window has to wait, as it did for the alerts. A sheet
says this on macOS without a word. A separate window beside an archive window
that does not answer would not. Other archive windows go on working beside it.

With Compress in the Finder the assistant is a window of its own on macOS. No
empty archive window opens behind it, also when the Finder has to start
ArcForge first. The archive window comes when the archive is being written.
Cancel leaves no window behind, and ends ArcForge if there was none before.

On Linux it is the same: when Compress starts ArcForge, or when it needs a new
window, that window shows New Archive and nothing else, and becomes the archive
window when the archive is made. Beside an archive window New Archive is a
dialog of it: it stays in front, and comes to the front when somebody clicks
the archive window. X11 gets this relation from ArcForge. On Wayland only the
toolkit of a window can set it, and winit does not, so the order is up to the
compositor there.

An alert, a file panel and the password prompt belong to New Archive, not to
the archive window behind it. While one of them is open, New Archive takes no
input.

Closing the archive window while New Archive is open asks once, with an alert,
when somebody has given answers or pressed Create. Nothing is written while
that question is open. When nobody has changed anything, both close without a
word.

Closing the window while an archive is written asks too: **Stop Writing** or
**Keep Writing**, which is the default. When the archive is finished before
somebody answers, the question goes away and the window closes. When the user
logs out, restarts or shuts down, macOS and Windows do not wait for an answer,
so ArcForge stops its work without a question and leaves no unfinished file. A
desktop without a program for alerts keeps the window once and says why. The
second try closes it.

## Options

| Option | For | Against |
| --- | --- | --- |
| One form with every setting | One click to anything | The page that nobody reads; the preset editor has 25 rows |
| Settings in the save panel, beside the format | Few windows | The portal of Linux has no such place, and a password does not belong there |
| Pages with a list of steps (chosen) | One question at a time, and every choice in sight | More code in the native forms |
| Pages without a list, as old setup programs | Simple | Nobody sees where they are or what they chose |
| A short form with a draft of its own | Easy to add | Answers are copied between two drafts, and one that is forgotten is lost in silence |
| A short form over the same draft (chosen, #1165) | There and back keeps everything | The form has to say what it does not show |

The window uses the form model of Settings and of the preset editor. It got
steps with a state, a row of buttons, radio buttons with a line of text, a
slider, a disclosure, a note with a button and a pair of password fields. WinUI
comes later for all these windows together
([#843](https://github.com/stokaro/arcforge/issues/843)).

## Ideas from other programs

Only concepts were taken.

- BetterZip 6 names its save presets after the result ("Clean and Zip",
  "Compress and Split for DVD"). The purposes do the same for people who have
  no presets.
- Xcode's assistant for a new project is a sheet with pages, and its scheme
  editor shows each step with its choice under the name.
- Windows asks assistants for one main question on each page, in larger text,
  and for buttons that say what they do. Create says it, Finish does not.
- GNOME and KDE assistants say Back and Next.

## The result

Create takes a copy of all answers. The check of the place, the question about
a name and the job work on this copy, and never read the pages again. The copy
holds the password together with the wish for one. If the two do not agree, the
job refuses, and Protection says why. Until there is a result the pages are
off, and only Cancel works. An answer that arrives late, for example a folder
from a panel, waits until the pages are open again.

Then the writing starts. The window closes, and the archive
window shows the progress with Stop, as before. When the writing fails before
anything is saved, for example because the name is taken, the window comes
back on the page where the problem can be solved, with everything that was
entered, and the reason names the file or the folder.

Parts of an earlier archive in the folder are a question of their own, because
a reader would take them for parts of the new one. ArcForge names them and
offers a free name or the Trash. It never deletes them without this answer. The report about several archives stays an alert: it asks nothing.
