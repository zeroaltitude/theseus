// What each panel is for (theseus-onxwh): the words behind the "?" at a panel's top right, in one place, keyed by the
// panel's `help` id (`<Panel help="bridge.pulse">`). Each says the Goal (the question the panel answers), How to read it
// (the axes, units, colours, and what one point, bar or row is) and Why it matters (what to do when it looks bad). A new
// panel adds an entry here; `test/explainers.test.ts` fails a panel whose id has none, and an entry no panel uses.
// Pure: no imports.

import { DROP } from '../protocol.gen/PlanWords.ts'

export interface Explainer { goal: string; read: string; why: string; /** the page draws kinds of work: their table is told under the words */ kinds?: true }

export const PARTS = [['goal', 'Goal'], ['read', 'How to read it'], ['why', 'Why it matters']] as const

const e = (goal: string, read: string, why: string): Explainer => ({ goal, read, why })
/** The same, with the table of kinds as a legend. */
const k = (goal: string, read: string, why: string): Explainer => ({ goal, read, why, kinds: true })

export const EXPLAINERS: Record<string, Explainer> = {
  // ---- the simple pages (src/simple): Benchmarks
  'simple.bench.standing': e(
    'Say, one line a benchmark, where Theseus stands against the best harness that was measured beside it.',
    'Each row is one benchmark. Theseus\u2019s pass rate is the share of trials it solved; the two numbers in brackets are the range the true rate is likely in, given how many trials ran. Beside it is the best other harness on the same benchmark. It says ahead or behind outright only when the two ranges do not overlap; when they overlap it says which way the rates lean and that the run does not settle it. \u201cA different model\u201d means that harness ran another model, so the row compares more than the harness.',
    'It is the honest short answer to \u201chow good is it\u201d. A row that reads behind is where the next release should look; a row that is not settled needs more trials before anyone claims a lead or a loss.'),
  // ---- the simple pages (src/simple): Telemetry and Configuration
  'simple.telemetry.running': e(
    'Say what Theseus is doing at this moment, and what is holding it back.',
    'Each figure is a count taken now from Theseus itself, and one with a line under its name opens the things it counts: conversations and tasks working, tool calls started and not yet finished, approvals waiting for you, turns held back because Theseus runs only so many at once, and wakes due. The line under a figure says what makes up the rest. The table view lists the same figures.',
    'A figure that is not what you expect is the place to look first. Approvals waiting means something is stopped until you answer; turns held means Theseus is at its limit and new work queues.'),
  'simple.telemetry.failures': e(
    'Show what has gone wrong in the window chosen above, so a problem is seen before someone reports it.',
    'The number is how many failures Theseus wrote down in that window: a tool that failed, a turn that failed, a request refused, a model error. Press it, or a kind, to see each one. Under it are the kinds, the most frequent first, with how long ago each last happened. The table view lists the newest failures one by one with what each said.',
    'A kind that repeats is a fault, not bad luck. Open the Ledger tab to read the rows around it, or the Safety tab when the kind is a refusal.'),
  'simple.telemetry.hours': e(
    'Show what each of the last 24 hours cost, so a costly stretch is seen for when it happened.',
    'One bar is one hour, from the left the oldest to the right the hour running now; those two are lighter because each is only part of an hour. The height is what the model calls of that hour cost; the line above says the whole and the dearest hour. Hold the pointer over a bar for its figure. The table view adds the calls and the turns.',
    'A tall bar at an hour you were not working is work Theseus did on its own. Open the Spend tab to see which model and which session it was.'),
  'simple.telemetry.turns': e(
    'Show when Theseus worked over the last 24 hours.',
    'One bar is one hour and its height is how many turns ended in it; the lighter bars at the ends are parts of an hour. The table view has the figures.',
    'An empty stretch when work was due means something was held or waiting. A busy one beside a cheap one on the spend chart means many small turns.'),
  'simple.telemetry.newest': e(
    'List the turns that ended last, so you can open the one you are wondering about.',
    'One row is one turn, the newest first: a tile that says whether it was in a conversation or in a run of some work, that one\u2019s name (and \u201cfailed\u201d when the turn did), the model that answered, how long it took, what it cost and how long ago it ended. Press a row to see that turn whole. The table view has the exact times.',
    'Numbers above say that something was slow or costly; this is the way to the turn that was.'),
  'simple.telemetry.latency': e(
    'Show how long each model takes to answer, so a slow model is noticed.',
    'One block is one model. Typical is the middle call of the window; slow is the one in twenty that took longest. The first word is how long until anything came back; in all is until the answer was complete. The bar compares the models by their typical whole answer. The table view has every figure.',
    'A model that is slow to its first word makes every conversation feel stuck. When the slow figure is many times the typical one, the provider is struggling, not the question.'),
  'simple.telemetry.headroom': e(
    'Show how much of each provider\u2019s allowance is left, before a limit stops the work.',
    'One block is one provider, from the limits it reported on its newest answer: requests and tokens left of what it allows in a window. A full bar is plenty, amber is running low (under half), red is nearly out (15 per cent or less). The table view gives the numbers and when they were reported.',
    'When a provider runs out, its calls wait or fail. Seeing it run low early is the time to slow the work or move it to another model.'),
  'simple.telemetry.spend': e(
    'Show what Theseus has cost, today and in the window chosen above, and where it went.',
    'The three figures are the spend since midnight, in the last hour and in the chosen window, in US dollars. Under them each model has a bar for its share of the window\u2019s spend. The line below says the total since Theseus began and the sum at which a single conversation stops to ask you. The table view gives each model\u2019s calls, tokens and cost.',
    'Spend is the one measure that only grows. A model that is most of the bar is where a cheaper choice would save the most; the Spend and Budgets tabs have the full breakdown.'),
  'simple.telemetry.machine': e(
    'Show whether the computer Theseus runs on is in good shape.',
    'Each line is one fact Theseus reports about itself: how long it has run, whether it is taking new work, disk room, memory, whether the store has refused anything, whether its secrets resolved, and the state of its configuration. A line in amber is worth a look; red is wrong. The table view says the same in words.',
    'Theseus stops writing when the disk is nearly full, and a refused record or an unresolved secret means something it needs is missing. These are the quiet causes behind a failure shown elsewhere.'),
  'simple.config.told': e(
    'Explain the setting you chose: what it does, what Theseus is running with, and how it is changed.',
    'The heading over it says which kind it is: one that can change while Theseus runs, one that is read once from the configuration file when it starts, or one changed at the command line. Under the words is what is in force now, where Theseus says so, and then the way to change it.',
    'It saves a search. When the way to change it is a button, that button leads to the control itself, which asks before it does anything that matters.'),
  'simple.config.live': e(
    'List every setting of Theseus that can be changed while it runs, and say where.',
    'One row is one thing you can change now, in plain words. The button on the right goes to the page that holds its control: a tab of this page, or another page of Theseus. Those controls are the same ones the Ship uses, and each asks you first where the Ship does.',
    'Nothing here needs a restart. If a setting you want is not in this list, it is in the next one, set in the configuration file.'),
  'simple.config.fixed': e(
    'List the settings that cannot be changed while Theseus runs, and say where they are changed.',
    'One row is a group of settings, with the sections of the configuration file they live in written in square brackets. Where Theseus reports what it is running on, that is shown under the words. The mark at the top says whether the configuration it started from was confirmed.',
    'Theseus reads this file only when it starts, so a change needs the file edited and Theseus restarted. Knowing which group a setting is in saves hunting through a long file.'),
  'simple.config.projects': e(
    'Say which project folders Theseus trusts, and let you change that or start a project.',
    'Each row of the list is a repository whose AGENTS.md and CLAUDE.md files Theseus reads as instructions, with who trusted it and when. Stop trusting takes two presses. Trust this folder asks first and says what will change. Start a project takes a title and what done looks like, one line each, and asks first, saying that it also sets up the project’s weekly review, which is written from the records and costs nothing.',
    'Those files tell Theseus how to behave in a repository, so trusting a folder is trusting its author. Check the list now and then, and stop trusting a folder you no longer want to guide it.'),
  'simple.config.standing': e(
    'Let you add a standing rule and answer what Theseus noticed about rules.',
    'The first part adds a rule that every conversation carries until you revoke it. The second lists rules proposed from a persona’s notes, each to keep or dismiss. The third lists questions Theseus asked because it was unsure whether to keep a rule, and why it asked; answer with two presses. Revoking a rule is on the Standing rules tab.',
    'A standing rule changes what Theseus does from its next turn, everywhere it applies. Keeping the list short and true is what keeps its behaviour predictable.'),
  'simple.config.personas': e(
    'Let you change a persona’s short fields, and bring an agent over as a persona.',
    'Pick a persona to edit its name, emoji, voice and how much it speaks first; Save is on only when something changed. To bring an agent over, give the place its files are in and a name, and press Preview: it lists the files that would come in and changes nothing. Import asks first and works only after a preview.',
    'A persona is who Theseus is in a place. Previewing first shows exactly what an import would copy before anything is written. Adding, retiring and writing a persona’s character are on the Personality tab.'),
  'simple.config.kinds': e(
    'Let you retire a kind of thing, and answer Theseus’s proposed topics one at a time.',
    'Only a kind that someone added is listed, because the kinds Theseus was built with are never taken away. Retire asks first and works only for a kind nothing uses: otherwise Theseus refuses and says what still holds it. Each proposed topic shows the conversation it is for and how sure Theseus is; Accept takes two presses, and a new topic with no name needs one typed. Reject is one press.',
    'Kinds and topics are how Theseus files what it remembers. Answering a proposal here is the same as on the Ontology tab, one proposal at a time, for when a bulk answer would be too blunt.'),
  'simple.config.judging': e(
    'Let you run, check and fill in the small judging model’s learning.',
    'Pick which part of the judging model to work on. Learn now runs its learning loop at once instead of tonight, which costs money and may put the new version in place, and asks first. Judge past events again goes back to a day you give and judges what the model missed; it spends money, asks first, and Theseus refuses unless its configuration file says you agree. Read the proof says whether the canary version beat the one in use, and changes nothing.',
    'The judging model decides small things all through Theseus. Learning keeps it good, and the proof says whether a newer version has earned a bigger share. Moving a version up or back by hand is on the Judging tab.'),
  'simple.config.initiative': e(
    'Show how welcome it is when Theseus speaks first, and let you say so.',
    'The numbers are the last seven days: how often Theseus spoke first, how many you welcomed and how many not, and how many promised follow-ups it kept. The two buttons mark the latest message Theseus sent first as welcome or not. Each is one press.',
    'Your answers are what Theseus counts when it decides how often to speak up. A run of thumbs down is a reason to set a persona to speak first less, in this tab’s personas panel.'),
  'simple.config.selfpause': e(
    'Let you pause Theseus’s self-improvement builds, and resume it after a halt.',
    'The line says whether the loop is halted. Pause new builds holds back builds that have not started; those running finish, and a restart of Theseus clears the pause. Let builds start again takes two presses. Resume after the halt appears only while halted, and asks first, because it lets every self step run again.',
    'A pause is the light way to say not now, and anyone can set it. A halt is the kill switch, and only you can resume from one. A halt and its resume are written to the record with who did it; a pause is held only while Theseus runs.'),
  'simple.config.servers': e(
    'Show each tool server Theseus started and let you restart one that has stopped working.',
    'One row is one server, with its state, how many tools it offers, and how many calls, errors and crashes it has had. Restart asks first: a call to it that is running right now is cut off, and its tools come back when it is up again.',
    'A tool server that has crashed or stopped answering takes its tools with it. Restarting is the first thing to try before changing its configuration.'),
  'simple.config.index': e(
    'Show whether the search index is healthy and let you rebuild it.',
    'The sentence says the index’s state and how it answers. Rebuild asks first and says what happens: the index is thrown away and built again from the record, so search is slower and less complete until it is done.',
    'The index is how Theseus finds what it remembers. If search answers look wrong or stay stale, a rebuild from the record is the repair; nothing it remembers is lost by one.'),
  'simple.config.pins': e(
    'Show which models are fixed in place and let you let go of them.',
    'The sentence names the live model and how many conversations and tasks are fixed to a model of their own. Release the live model goes back to the model the configuration file names, and asks first. Unpin every model releases the live model too and lets each of the conversations and tasks you fixed go back to the model it ran on before, and asks first.',
    'A fixed model keeps a conversation on it even after you change the live one. If a model is retired or too expensive, unpinning is how the rest of Theseus moves off it.'),
  'simple.config.imports': e(
    'List what was imported and let you erase one import completely.',
    'One row is one import, with how many of its conversations are still held. Erase… asks in words that give those counts and wants the import’s name typed before it will go, because it cannot be undone from here.',
    'Erasing is for an import that was wrong, private, or no longer wanted. The originals you imported from are not touched, so the import can be run again.'),
  'simple.config.google': e(
    'Say where Google sign-in and its access are managed, since a page cannot do it.',
    'The text names three commands for the computer Theseus runs on: one to sign in, one to see what it may do, and one to take the access back. Theseus refuses all of them from any page.',
    'This is a safeguard, not a missing button: a page open in a browser can never grant or remove access to your Google account.'),
  'simple.config.cli': e(
    'Say which settings can be changed while Theseus runs but only at its command line, and give the command.',
    'One row is a setting Theseus will change on request, from the command line on the computer it runs on and nowhere else. The command is on the right. Theseus itself refuses the same request from a page.',
    'It keeps the list of what can be changed complete, and says why a page has no button for one of them: the refusal is a safeguard, not a gap.'),
  'simple.bench.unranked': e(
    'Say which benchmark families the table does not rank, and why, so none looks missing.',
    'The sentence above the table counts the reports this build holds and the families they fall in. Each family is on the page once: a row in the table, or a line here with the one reason it is not ranked (it measures speed or memory rather than a pass rate, Theseus was only measured against itself, the run was too small, or a later run replaced it) and a link to its newest report. A family has several reports when it was run again.',
    'It keeps the table from reading as the whole of what was measured. Open a family\u2019s report before quoting it: the reason here is a summary, not the measurement.'),
  // ---- the simple pages (src/simple): Memories
  'simple.memories.search': e(
    'Find something Theseus remembers: a person, a topic, or a few words from a conversation.',
    'Type the words and press Search. Theseus puts them to its people and topics, to the notes it would bring to a conversation, and to the history that was imported, and shows what each found in its own card below.',
    'It is the quickest way to learn whether Theseus knows something, and where it learned it, before you rely on it.'),
  'simple.memories.holdings': e(
    'Say how much Theseus holds, so you know how wide a search is.',
    'The conversations Theseus has had with you, the conversations imported from elsewhere, the people and topics it has filed, and the notes in its index, which is what a search of its memory reads.',
    'A number far from what you expect, such as no imported conversations when you imported some, means a search cannot find what you are looking for.'),
  'simple.memories.kinds': e(
    'List the people and topics that match the words you searched.',
    'Each row is one person or topic, with a line under it: how a person is reached, or where a topic sits and how many conversations are filed under it. Choose one to open its page.',
    'A name is often the better way in: its page gathers every conversation that person or topic is part of.'),
  'simple.memories.recalled': e(
    'Show the notes Theseus would bring to a conversation if you asked about these words.',
    'Each row is one remembered passage, with where it came from and when. A note from a personal or partner-confidential conversation shows its label and keeps its words back until you open it. Searching writes nothing and asks no model.',
    'If the passage you were after is missing here, Theseus would not have had it in front of it either, and that is worth knowing before you ask it something.'),
  'simple.memories.episodes': e(
    'List the imported conversations whose title, place or topics hold your words.',
    'Each row is one conversation from the history that was imported, with its date, where it happened and how long it was. It matches on its title, its place and its topics, not on every word said in it.',
    'It finds a whole conversation by what it was about. Use the notes above when you are after one particular thing that was said.'),
  'simple.memories.open': e(
    'Read one remembered note whole, beside what the search found.',
    'It is the note as Theseus keeps it, every word. The links under it open the conversation it was taken from.',
    'A search shows only the start of a long note. Read the whole before you decide that Theseus knows a thing, or knows it wrongly.'),
  'simple.memories.source': e(
    'Say where what you are reading comes from.',
    'For a note it is the one conversation it was taken from; press it to open that conversation.',
    'A note without its source is hearsay. This is how to check it.'),
  'simple.memories.list': e(
    'List everyone, or every topic, that Theseus has on file.',
    'One row each, with a line under it. Type in the box to narrow the list; the row you choose opens its page on the right.',
    'It is where to browse when you do not have words to search for yet.'),
  'simple.memories.page': e(
    'Show what Theseus has on file for one person or one topic.',
    'For a person: how Theseus reaches them, the role it has written for them, and how many conversations they are in. For a topic: where it sits among the others, what it is, and what Theseus has been told to do in conversations under it.',
    'Theseus acts on this. A wrong role, a missing handle or a guidance that no longer fits changes how it behaves, so this page is where to check it. Changes are made on the Configuration page.'),
  'simple.memories.conversations': e(
    'List the conversations filed under this person or topic, the newest first.',
    'Conversations with Theseus come first, then imported history. Each row opens the conversation; a personal or partner-confidential one shows only its label until you open it.',
    'It shows what the page is built from. A conversation that does not belong here is one Theseus will wrongly count under this name.'),
  'simple.memories.below': e(
    'List the topics filed directly beneath this one.',
    'One row each, with how many conversations it holds. Choose one to open its page.',
    'A topic is easier to judge with its parts in view: a branch that is too large or empty shows up here.'),
  // ---- the simple pages (src/simple): Ops
  'simple.ops.needs': k(
    'List everything that is waiting for you, the longest waiting first.',
    'One row is one thing to answer: an approval, a budget question, a choice, a failure, or a piece of work that says it is blocked. Under its title are what kind it is, whose it is, and how long it has waited. The number here, and the one at the top of the page, is how many lines there are. Click a row to open it on the right, with its answers.',
    'Work behind one of these does not move until you answer. Clearing this list is the most useful thing you can do on this page.'),
  'simple.ops.flight': k(
    'Show what Theseus is working on right now.',
    'One row is one task or conversation that is running; a job it started is shown inside it, under Details, unless nothing running carries it, and then it has a row of its own. Under the title: what it is, what it is doing at this moment, the model it runs on, and when it last changed. A small amber number means it has asked you something. Click a row to watch it and to talk to it.',
    'If a row has not changed for a long time, or is doing something you did not expect, open it and steer it before it spends more.'),
  'simple.ops.planned': k(
    'Show what waits: tasks that are yours to do, what has a time, and what is blocked or paused, each with what ends the wait.',
    'The first are the tasks that wait for nothing but a person; the line under each says how it stands and where it is. On the clock is work with a time set: wakes, routines, watches and deferred starts, soonest first. Paused is work you or Theseus put on hold.',
    'It tells you what will happen without your asking. A step you do not want, or a wake at the wrong time, is cheaper to change here than after it runs.'),
  'simple.ops.conversations': k(
    'List your own conversations of these days, so any of them can be picked up again.',
    'One row is one conversation you wrote in, or have open, in which something happened in the last three days (a setting) and nothing is running right now, the one most recently active first. Older ones are in the drawer Quiet; those that only an agent or Theseus itself took part in are in Agents. The moment you write in one of those it is here, and it stays with you.',
    'This is how you start something from here: open the conversation it belongs in and say what you want. A message there starts a turn, which then shows under In flight.'),
  'simple.ops.drawer': k(
    'Show one of the drawers: what is not shown until you ask for it.',
    'The page shows what matters now. Everything else is in a drawer, with its number on the button: Done, Failed, Dismissed and Won’t do hold what ended, the newest first; Agents holds what no person takes part in; Quiet holds your conversations in which nothing happened for three days. Press one or several to see them in place of the lists, and Now to go back. Keep open has it open with the page every time.',
    'Nothing that waits for you is ever only in a drawer: a question or a failure is under Needs you, whoever started it.'),
  'simple.ops.details': e(
    'Show the facts and the controls of the piece of work whose conversation is open beside this.',
    'At the top is how it stands, then its controls: pause, stop, cancel, change the model or the mode, or run it again. Below are its facts and its record. On a screen with less room the same thing is the Details tab over the conversation.',
    'The conversation says what it thinks; this says what is true of it. Both in sight saves going back and forth while you decide.'),
  'simple.ops.session': k(
    'Open one piece of work whole, to watch it and to guide it.',
    'Talk is its conversation, live, with a box to write to it: a message sent while it works steers the running turn. Anything it has asked you is answered at the top. Details holds its facts, its controls (pause, stop, cancel, change the model or the mode) and its record. With nothing chosen, the first thing waiting on you is shown. Keys work here: j and k move, tab goes to the next thing that waits on you, y and n answer it; ? lists them all.',
    'This is where you act. Answering, steering, pausing and stopping here are the same acts as everywhere else in Theseus, and each is written to the ledger.'),

  // ---- the simple pages (src/simple): Work
  'simple.session.around': k(
    'Show what this session sits among: the panel it is a role of, and the runs it started.',
    'A panel is one box: its name, how it stands, then its roles in the order they run, each with what it does or came to. Below are the runs started from this session, the last touched first. A shape and colour say the state, and the amount is what that session cost. Press one to open its own page.',
    'A run\u2019s report makes most sense beside the work around it. This column saves going back and forth to see it.'),
  'simple.work.projects': k(
    'Find any work Theseus holds, and choose the project to look at.',
    'The search looks through everything Theseus lists: titles, goals, what done means, evidence and reports. Under it are four lists across every project, each with how many it holds. A project is one row: the ring round its tile is how much of it is done, the number says the same, the line under its name is its next open date, amber when that has passed, and a dot with a number is how many of its runs are still going. Closed projects are behind their own line.',
    'It is the way in. An amber date is a promise that has slipped: move the date or the work. Looking around changes nothing; what you press says at once what it did, and most of it has an Undo.'),
  'simple.work.project': k(
    'Show one project whole: what it is for, when its next date is, how far it has come and what hangs in it.',
    'The line down the left is the project\u2019s course: a station for each milestone by date, filled when done, gold when next, an amber diamond when late, and a mark for today. Under a station is its work. The tile that leads a row says what kind of thing it is (the table below); its state has its own circle and word. A part of a task hangs from it by a line. The cost counts only the runs listed, each session once, and says when some are left out: it is not a bill for the project.',
    'It answers what is late, what is next and what is stuck in one look. A task that waits says what it comes after; one that needs you has its answers on its line, or is answered on Ops when a run of Theseus asks. Hover a task for its Done; choose it to rename it, date it, move it or mark it ' + DROP.state + '.'),
  'simple.work.item': k(
    'Open one piece of work, read it whole, and say what becomes of it.',
    'First it says what it is, then how it stands and what ends the wait. Under that are your answers: have Theseus do it, do it yourself, Done, Pause, ' + DROP.act + '; then a reminder, Move, Edit and a part under it. The first shows what Theseus is told and the budget before anything starts. Each says what it did and offers Undo. A run has none of these: its buttons are on Ops. Then comes what a run came to, what done means, and the evidence.',
    'It should be enough to judge the work without reading its conversation, and to settle it where you read it. What is Theseus’s it carries to an end by itself, and tells you. To read every word of a run, open its session.'),
  'simple.work.list': k(
    'Look across every project at once: what waits for you, what works, what is finished, what Theseus changed since you looked, or what a search found.',
    'A finished card gives the answers in the order you would ask them, with the project, when it ended and what its session cost under a line. Cards are grouped by day; one with no end time stands at its last update, and says so. What has been marked reviewed is left out until you ask for it, and nothing is claimed about the rest. What Theseus changed while you were not there is a line for each time, with an Undo for all of it.',
    'It is the quick way to catch up. A card with an amber line has something left for you to do.'),
  'simple.work.inbox': k(
    'Hold the tasks that have no project yet: yours, and what Theseus wrote down for you to look at.',
    'Each line says what the task is, how it stands, where it came from and how long it has been here. Type a line at the top and press Enter to add one. Done ends it; choose it to move it to a project, rename it, date it or mark it ' + DROP.state + '. A line can say at once whose it is: For Theseus, or For me. Choose several with the boxes to move them or mark them ' + DROP.state + ' together: the list is shown first, and Undo takes it all back. What has ended is under one line at the foot.',
    'A task nobody files is a task nobody does. Say of each whose it is: what is Theseus\u2019s it carries to an end by itself and tells you, with Undo; what nobody said it asks about once.'),
  'simple.work.today': k(
    'Show what is on today and in the six days after it: your calendar beside your tasks.',
    'Each thing stands beside its time, and the line across is now. An event has its calendar\u2019s colour at its side; press it for its place and its links. A task is the line it is everywhere, and says what Theseus does about it: it reminds you, it is on it, or it is yours. Under today stand what asks you something, what is late, and what Theseus works on without a date. Days with nothing on them are one line.',
    'It is what your morning note says, with the week after it. An event is changed in your calendar, a task\u2019s date on its own page. Theseus writes into your calendar only when you ask it to.'),
  'simple.work.feed': k(
    'Keep in sight what goes on in every project while you read one of them.',
    'The first list is the runs at work now. The next dates are the ones the projects themselves carry, the soonest first and amber when passed; they are dates, not a judgement of what is ready. Last is what finished most recently, with its report\u2019s first line.',
    'On a very wide screen there is room to see something finish without leaving what you are reading.'),
  // ---- the simple pages (src/simple): Ops, a long-horizon task (also drawn on the Ship's Operations page)
  'simple.ops.horizon': e(
    'Show a long-horizon task whole: what is planned for it, what comes next, and what it is waiting on, and let you change the list of steps.',
    'The count is steps or milestones done of the total. Plan holds the dated milestones. Doing now and Next steps are the steps under the project that are being worked and that no one has begun. Waiting on names each thing that is stopped and why: it waits for a person, another step, a change you have not answered, or a date that has passed.',
    'Long work only moves if the next step is right and nothing is stuck. Add a task to say what should come next; press Done on one that is finished, and Undo if it was not. Both are written to the ledger.'),

  // ---- the Ship
  'ship.watch': e(
    'Answer the six questions an operator asks first: what is working, what waits for me, what is slow, what has it cost today, what went wrong, and what happened while I was away.',
    'Each plate is one question with its number. “Show” (or the keys 1 to 6) lights just those ships on the chart; “since you last looked” counts what happened while this browser was away, and can replay it on the time machine. Minimize slides the whole panel away; the tab on the right edge brings it back.',
    'It is the quickest way to see that something needs you. A waiting approval, a slow job or a spend beyond the day’s usual is a reason to click through to that session before it costs more.'),
  'ship.depth': e(
    'Say how close the camera is to the work, and move between the four depths.',
    'Fleet is every place and session; Ship is one session with its turns and tool calls; Turn is one turn’s model calls; Call is one call’s data. The lit dot is where you are. Scrolling the chart moves it too.',
    'When a ship looks wrong at fleet depth, go down a depth at a time to find the turn and the call that caused it, instead of searching the ledger.'),

  // ---- a session's content labels (theseus-emqbm)
  'session.unlabel': e(
    'Take one content label off one session, from the link every reply\u2019s footer carries, at any time after the label went up.',
    'The session and the label are the address you followed, and the line under them says what that label does to the session. Nothing changes until you press Remove: the page asks once because the removal cannot be undone from here, and because removing injection gives up the refusal that `[content_based_security] injection = "refuse"` would otherwise apply. What happened is said in the daemon\u2019s own words, including when the label is already off.',
    'A label a reply shows is a label the session is still carrying: secret, confidential and personal mark what the session holds, and injection says something tried to steer it — the call still ran, and only `[content_based_security] injection = "refuse"` refuses its writes, programs and sends. Taking one off is how the operator says the item that raised it was fine, and the label and its removal stay in the ledger either way.'),

  // ---- the Agenda (theseus-p17fd)
  'agenda.week': e(
    'Show the week ahead on one strip: what is due, what runs, what is being watched and what starts, with the week just gone for the routines.',
    'Seven columns, a day each (d zooms to one). Behind, your meetings in each calendar’s colour, a sensitive one hatched with a lock (⇧R hides its titles). Right: Theseus’s marks (● reminder, ○ check-in, │ run due, ✓ ✗ runs, ▷ a start, ⚑ milestone). Left: thin bars for what ran. ◆ is a clash; the cyan line is now. A click opens its verbs; drag a reminder or start to move it.',
    'It is the one place to see every horizon at once. A crowded hour, a run that failed, or a reminder at the wrong time is cheaper to fix here than after it fires.'),
  'agenda.routines': e(
    'Show each routine with its schedule, its last run and what it costs, so you can tell a routine that earns its keep from one that does not.',
    'One row a routine: when it runs next, how its last run ended and what it cost, its 30-day record, the month spent against its limit, and a line of the cost of each of its last runs. The arrow opens the last 30 runs.',
    'A routine that fails, or whose cost line climbs, is spending your money for nothing. Pause it, or open its last run to see why.'),
  'agenda.watches': e(
    'Show what Theseus is waiting on in the world: each watch, its condition and the last value it saw.',
    'One row a watch: what it checks, the condition it waits for, the last value and when it was seen, how many checks it has made and when it gives up. A red mark says why its last checks failed.',
    'A watch that has failed three times in a row is checking nothing. Cancel it or fix what it looks at.'),
  'agenda.projects': e(
    'Show the projects Theseus is carrying, how far along each is and what is due next.',
    'One row a project: its goal, a bar of steps done over steps in all, milestones done, the next milestone with its date, anything overdue and when its review is.',
    'An overdue milestone is the first sign a project is slipping. The next date tells you what to look at before it does.'),
  'agenda.wakes': e(
    'Show the wake-ups Theseus has set for itself and for you, with a way to pause or cancel each.',
    'One row per wake: the note it will act on, its short id, the session or task it belongs to, its state, when it is due and how long from now, and a series when it repeats. Pause holds it; Cancel removes it.',
    'A wake that never fires, or one that fires too often, explains a session that is silent when it should work, or busy when it should rest.'),

  // ---- the Bridge
  'bridge.latency': e(
    'Show how long the model takes to answer, call by call.',
    'Across is time; up is milliseconds on a log scale (each gridline is ten times the one below). A ring is a call’s first token (how soon it began to answer) and a dot its total time; the colour is the model. The two hairlines are the range’s medians.',
    'A cluster that drifts up, or a model far above its usual line, means the provider is slow or the prompts have grown. Slow first tokens with ordinary totals point at the provider; long totals at long answers.'),
  'bridge.flow': e(
    'Show where the money went, by provider, model and session.',
    'A flow from left to right: each provider splits into its models, each model into the sessions that spent on it. A band’s width is its dollars in the chosen range. Click a session to open it.',
    'A wide band into one session is where to look first when the bill is higher than expected: open it to see which turns spent, and whether the model was the one you meant.'),
  'bridge.start': e(
    'Show how long the daemon’s last start took, phase by phase.',
    'Each bar is a start phase, measured from the process starting, on a log axis of milliseconds. Phases before serving are in the accent; later ones are grey. The lines mark the budget and the moment the daemon began answering.',
    'The daemon promises to answer within a fixed budget after it starts. A phase that grew is where startup work crept in front of serving.'),
  'bridge.turns': e(
    'Show every finished turn: when it ran, how long it took, and what it cost.',
    'Across is time; up is the turn’s duration on a log axis; a dot’s area is its cost. A triangle is a turn that failed. Click a dot to open its session.',
    'Big dots high up are the slow, expensive turns. A run of triangles means a failing tool or provider; open them to read the error.'),
  'bridge.tools': e(
    'Show how each tool is doing: how often it is called, how often it works, and how long it takes.',
    'One row per tool: its calls, the share that succeeded, its median and 95th-percentile time, and a bar of its total time on one shared scale. A failure or denial is named in words with a mark.',
    'A tool with a falling success share or a long 95th percentile is slowing every turn that uses it. A denial means the gate refused it: check Policy before assuming a bug.'),
  'bridge.context': e(
    'Show which sessions carry the biggest prompts.',
    'One bar per session: its latest estimated prompt size in tokens, on one scale, largest first. The small line beside it is its size at each compile; a drop is a recompile that shrank it. Click to open the session’s context.',
    'A big prompt costs more on every call and leaves less room for the work. A session near its window needs compacting or a fresh start.'),
  'bridge.mix': e(
    'Show what kinds of tokens the newest model calls used.',
    'Each column is one of the newest 48 calls, oldest to newest. Its height is its tokens, stacked by kind: input, cache reads, cache writes and output, in the same colours as the money river.',
    'Cache reads are the cheap tokens. A column that is mostly fresh input where there used to be cache reads means the cache missed, and the call cost more than it should.'),
  'bridge.pulse': e(
    'Show the rhythm of everything the daemon records.',
    'One row per family of ledger event, all on the same time axis. Each column is a time slice and its height is the number of rows, scaled for that row alone so a quiet family’s rhythm still shows. The cursor reads every family at once.',
    'A flat row where there was activity, or a burst in the fault family, tells you when something started or stopped. Use the time to choose a range or open the Ledger.'),
  'bridge.fleet': e(
    'Give the state of every execution and the sessions active most recently.',
    'The bar is the executions by state, each segment’s width its share, with the words and counts below. The list is the six most recently active sessions with their state. Click one to open it.',
    'Executions waiting or failed are the ones that need a person. If the count of running turns is at the ceiling, new turns queue.'),
  'bridge.fuel': e(
    'Show how much room each provider’s rate limits leave.',
    'A meter per provider for requests and for tokens: the fill is what is left of the limit, from the newest call’s response headers. It turns amber, then red, as headroom shrinks.',
    'A provider near its limit will start to refuse or slow calls. Spread the work out, or lower the load, before it does.'),

  // ---- the Fleet
  'fleet.list': e(
    'List every session or execution, so you can find one and open it.',
    'One row per session (or per execution, with the switch above): its state, title, place (where it came from: the CLI, a direct message, a channel), cost and last activity. Sort or filter at the top; click a row to open its deck. Executions show their queue, budget and a cancel.',
    'This is where to find the session that is stuck, silent or spending. Cancelling an execution here stops a turn at once.'),
  'fleet.graph': e(
    'Show who started whom, and who reports to whom.',
    'Each node is a conversation or a task (an agent Theseus started); an arrow runs from the one that started the other. Click a node to open its conversation.',
    'It shows why something is running: a task nobody remembers starting has a parent here. Follow the arrows up to the conversation that owns it.'),

  // ---- Actions
  'actions.approvals': e(
    'Collect every tool call waiting for your decision.',
    'One card per call: the session, the tool, what it would do and why it asked. Approve or decline.',
    'The session is paused until you answer. A long list means work is blocked on you.'),
  'actions.calls': e(
    'Follow each tool call through its life.',
    'One row per call, newest first: planned, then authorized, dispatched and settled, with its tool, its session and its outcome. Pick an execution to narrow the list to its calls.',
    'A call stuck before “settled” may have been lost in a crash or may still be running. A denied or failed call explains why a turn went the way it did.'),
  'actions.wakes': e(
    'Point to the wake-ups Theseus has set, which moved to the Agenda page.',
    'One line: how many wakes are set and when the next is due. Click it to open the Agenda, where each wake keeps every field it had here and its Cancel.',
    'A wake that never fires, or one that fires too often, explains a session that is silent when it should work, or busy when it should rest.'),
  'actions.postures': e(
    'Show how each tool is treated by the gate, and tighten it.',
    'One row per tool with its posture: open (runs), notify (runs and tells you) or approve (asks first). Tighten makes it ask more; untighten undoes your tightening.',
    'Tightening a tool is the fast way to make Theseus ask before something risky. The floor, the things that always ask, cannot be loosened here.'),
  'actions.families': e(
    'Show which families of tools each kind of place loads, and which it leaves for the model to ask for.',
    'One tab per kind of place (the CLI, a direct message, a channel, a task, a headless run). Each family is loaded or deferred, with the reason (a default for the place, used in a share of its turns, or unused for days) and its use in the window: turns that used it, searches that found one of its tools, and misses, a call to a tool that was not loaded.',
    'Every request reads the tools it loads, so a family nobody uses costs tokens on every call. A miss is a deferred family someone needed: it is what moves a family into the loaded set.'),
  'actions.tasks': e(
    'Show the plans and steps Theseus is tracking.',
    'One row per plan or step: its state, owner, claim and version, with a waiting change and its card where there is one.',
    'A plan or step that is claimed but stale is work nobody is doing. A waiting change to its goal needs your answer.'),
  'ops.board': e(
    'Show every live piece of work by what it needs: your answer, its work, a pause or a queue, a time today, or its report.',
    'Five columns: Needs you (the longest waiting first), Working, Paused·queued, Scheduled (deferred starts, wakes and routine runs due today; its counter reads “scheduled today”) and Done (today, then older, fifty at a time). A card is a plan, a step, a task, a conversation, a job or a wake, with its progress line, its place (where it came from) and the model it runs on. A step not yet started is to do and has no column. j and k move along a column, h and l across.',
    'It is the one place that says whether a piece of work is still going. A task waiting on a long command is working, and a paused one is held until you resume it.'),
  'ops.graph': e(
    'Show how the work hangs together: which conversation started which plans and steps, and which task is carrying out which.',
    'The work sits in one swimlane: each conversation is a card at the left, and everything it started hangs from it. A plan is a card with a fold and “n of m” done; a step is a card with a checkbox glyph; a task is a badge strip on the step or plan it carries out; a job is a pill. A colour says the state: needs you, working, to do, paused·queued, scheduled today, at rest or done.',
    'It shows why something is running and what it is part of. A plan stuck at 2 of 5 points at the step that holds it, and a task nobody remembers starting sits on the card it belongs to.'),
  'ops.words': e(
    'Say what the page’s words mean: conversation, plan, step, task and job.',
    'A conversation is where you talk with Theseus in one place (a DM, the CLI, a channel, the cockpit), one turn at a time. A plan is work broken into parts, with steps and smaller plans in it. A step is one piece of work, checked off when done. A task is an agent Theseus starts to carry out a step or a plan on its own, with its own budget. A job is a command run for a turn or a task, such as a build or a test run.',
    'A task is only ever the running agent: what is stored and shown as work to do is a plan or a step. Also: a turn is one run of the model from a message to its reply, an ask is anything waiting on your answer, and a wake is a time Theseus starts work by itself.'),
  'ops.queue': e(
    'List everything that waits on you, in one place, the longest waiting first.',
    'Each card is one thing to answer: an approval, a budget, a change to a step’s goal, a question or a failure. Its glyph and word say which; the bar under its top says how much of its time is left. Tab moves to the next; Enter lays out the whole card; y, n, 1 to 6, r and d answer the one under the cursor.',
    'A question that waits holds its work. A new one slides in where its age puts it, so the cursor never jumps away from what you are reading.'),
  'ops.inspector': e(
    'Show the selection whole: its facts, its questions and its verbs.',
    'A plan, step, task, job or conversation shows every field the Board has for it, its questions answered in place, and its verbs (pause, stop, cancel). A queue item shows its full question.',
    'It is where you act on one thing without leaving the page: every verb is one call to the daemon, as the same act from any other surface.'),
  'tasks.new': e(
    'Start a task from the page: an agent that carries out a piece of work on its own.',
    'A brief, an optional title and budget, and the conversation it goes under (your Home when none is chosen). It starts the task at once, with no model turn, and scrolls to its row.',
    'A task works on its own with its own budget and reports back to where it came from, so a long piece of work does not hold a conversation.'),
  'actions.taskgraph': e(
    'Show the plans and steps as a tree, and as a graph.',
    'The tree nests each plan or step under the one it belongs to. The graph view draws the same plans and steps as nodes and arrows; click a node for its detail. It shows the present only.',
    'It makes a stuck chain visible: a step waiting on another shows as an arrow into the one that holds it.'),

  // ---- Boundaries and Policy
  'bounds.gate': e(
    'Show the approvals waiting and the rules you have tightened.',
    'The waiting approvals with their buttons, and below them every tightening (“ask like this in future”) with its undo.',
    'The gate decides what runs without asking. Review the tightenings now and then: an old one can ask for things you no longer care about.'),
  'bounds.sandbox': e(
    'Show the jobs running in the sandbox, and what finished ones left behind.',
    'Live jobs list their command and how long they have run. Finished jobs show what they left in scratch; cancelled jobs show the verdict that stopped them.',
    'The sandbox is the hard wall around a job. A job that stays long, or leaves a lot behind, is worth a look.'),
  'bounds.broker': e(
    'Show which program or tool is handed which secret.',
    'One row per grant: who it goes to, the secret’s name (never its value), how it is handed over, and how many times it was used. Withholdings are listed too.',
    'A secret in more places than you expect widens what a mistake can reach. Remove a grant here from the config.'),
  'bounds.places': e(
    'Show each place Theseus reads and speaks in, and what it may do there.',
    'One row per place. “Private: everything” means only you can read it, so every tool is allowed; “shared: public tools” means others can see it, so only public tools run. A warning names anyone else who can view a private channel; a ceiling narrows what the place may do.',
    'The place rule keeps private material out of shared rooms. A private place others can view, or a ceiling that is too loose, is the first thing to fix.'),
  'bounds.egress': e(
    'Show which hosts sandboxed jobs reached, and which they were refused.',
    'The counters give connections, bytes up and down, and refusals since the start. Below, one row per host a job reached (connections and bytes) or was refused, with the job and the reason.',
    'Sandboxed jobs may reach only the hosts allowed to them. A refusal you did not expect means a job tried to go somewhere it should not, and a host you did not expect among the reached ones is worth a question.'),
  'policy.defcon': e(
    'Show DEFCON, the Theseus-wide notice of how worried you should be, with the signals behind it, and let you acknowledge the hard ones.',
    'The title is the level (4 normal, 3 Watch, 2 Guarded, 1 Locked; lower is worse) and how many signals are open (soft ones of the last 72 hours). One row per open signal: hard ones hold the level until you acknowledge them, soft ones clear by themselves after a quiet day, and one older than 72 hours still open is marked old. Acknowledge clears exactly the signals listed, after a confirmation.',
    'Nothing is closed or locked by any level: it is a notice. A hard signal means something went wrong that you should look at today; acknowledge it once you have.'),
  'policy.tightenings': e(
    'List the tightenings: “make actions like this ask in the future”.',
    'One row per tightening with the tool and the condition it applies to, and an undo.',
    'Each one makes Theseus ask where it would have run. Undo one when it is only adding noise.'),

  // ---- the Ledger
  'ledger.kinds': e(
    'Show what kinds of rows the record holds, and how many of each.',
    'A treemap: each tile is a kind of row, its area the number of rows, grouped under its family’s header. Click a tile to filter the list to that kind.',
    'A kind that suddenly dominates means something is looping or logging heavily.'),
  'ledger.overtime': e(
    'Show when the rows were recorded.',
    'Across is time, in slices of a ninetieth of the record; a column’s height is the number of rows, with the faults drawn on top in the fault colour. Drag across it to filter the list to that time.',
    'Bursts and gaps show when the daemon was busy, stopped or failing. Brush a burst to read exactly what happened.'),
  'ledger.rows': e(
    'List the ledger’s rows, the append-only record of everything Theseus did.',
    'One row per record, oldest to newest: its position, time, kind and a summary. Filter by kind, session or text; “follow” keeps the newest in view. Click a row to read it whole.',
    'The ledger is the truth: when a view and the record disagree, the record wins. Search it to answer “what exactly happened?”'),
  'ledger.row': e(
    'Read one ledger row whole, as it was recorded.',
    'The row’s fields and its raw payload.',
    'It is the evidence behind a summary line: use it to check what was really recorded.'),
  'ledger.nodes': e(
    'List what was said and done, node by node.',
    'One row per node of the store, newest first: its session, its kind and a preview. Click one to read it.',
    'Nodes are the conversation and the tool results themselves. Read them when the ledger says a turn happened and you want to see what was said.'),
  'ledger.node': e(
    'Read one node whole, as stored.',
    'The node’s fields and its body. It is read only.',
    'It is the exact text the model saw or produced, with nothing summarised.'),

  // ---- Money and Economics
  'money.river': e(
    'Show where every dollar went.',
    'A flow from left to right: sessions into the profiles and models they ran on, into the kinds of tokens they bought (input, cache reads, cache writes at five minutes and at an hour, output), into the sea, the total spent. A band’s width is its dollars. Sessions past the top few fold into “others”.',
    'It shows at once which session, model and token kind is expensive. Wide cache-write or fresh-input bands where cache reads should be point at a prompt that keeps changing.'),
  'money.pace': e(
    'Show how fast money is being spent now.',
    'The dial is dollars an hour, on a scale that grows with the pace (a dollar, ten, a hundred). The columns below are the last hour in five-minute slices, each one’s dollars.',
    'A pace far above your norm means a runaway loop or an expensive model. The budgets and the daily ceiling will stop it, but the dial tells you first.'),
  'money.budgets': e(
    'Show every spending limit, and how much of it is left.',
    'One row per budget: where its limit comes from, what is held for calls in flight, what is left, and what it has spent over its life. Tasks sit under their session with their carve. Below: the burn per hour, recent resets, the judge’s day and the AWS hands.',
    'A budget near its limit makes that session ask or stop. Raise it here before it blocks work you want done.'),
  'money.questions': e(
    'Collect the budget questions waiting for you.',
    'One card per question: which session or task reached its limit and how much more it needs. Answer with the card’s buttons.',
    'The session holds at its limit until you answer, so each is work waiting on you.'),
  'economics.spend': e(
    'Show spend over time, model by model.',
    'Two small charts on one time axis, each on its own scale: dollars, and tokens, with a column per time slice stacked by model in each model’s colour.',
    'A model that grows to dominate the stack is where the money is going. Compare with latency to judge whether it is earning it.'),
  'economics.kinds': e(
    'Show what kind of tokens the money buys.',
    'The total, then one bar split by token kind: input, cache reads, cache writes, output. Each kind’s share is its width.',
    'Output and fresh input are the expensive kinds. A large cache-write share means prompts are rewritten rather than reused.'),
  'economics.tree': e(
    'Show spend by provider, then model, then session.',
    'Horizontal bars on one scale: each provider’s total, its models’ bars in their colours, and under each model its sessions.',
    'It answers “who spent it?” down to a session. Start at the longest bar.'),
  'economics.sessions': e(
    'Show what each session cost.',
    'One horizontal bar per session on one scale, stacked by model. The title says when only the top sessions are drawn; the table lists them all.',
    'The long bars are the sessions to review. A session that cost a lot for little is a candidate to retire or cap.'),
  'economics.latency': e(
    'Show how fast each model answers.',
    'A strip per model on one log axis of time: a ring above the line is each call’s first token, a dot its total.',
    'A model that is both slow and expensive is the first to replace. A wide strip means its speed is unpredictable.'),
  'economics.caching': e(
    'Show how well the provider’s prompt cache is paying, profile by profile.',
    'One row per profile: of its input, the share read from the cache, the tokens written to it, and the dollars saved at the catalog’s prices, net of what the writes cost over plain input. A profile whose writes cost more than its reads saved says so with a mark and a word.',
    'A low read share, or a net loss, means prompts change early or the cache expires between turns, so you are paying to write what is never read.'),

  // ---- Speed
  'speed.start': e(
    'Show how long the last start took, phase by phase.',
    'Each bar is a phase from process start on a log axis of milliseconds; the lines mark the budget and the moment the daemon began answering.',
    'Starting fast is a promise. A phase over its line is startup work that should have moved after serving.'),
  'speed.starts': e(
    'Show how long every start has taken.',
    'Across is time; up is the time to start answering, on a log axis. A dot within the budget is in the ok colour; a triangle over it is in the fault colour.',
    'A rising run of starts means the daemon is getting slower to come up, usually with the size of its history.'),
  'speed.overhead': e(
    'Show the harness’s own time in each turn.',
    'One column per traced turn: the turn’s time less its model calls and tool runs, split into the disk commits and the rest. Taller is slower.',
    'Time the harness adds is time every turn pays. A tall column is a turn where Theseus itself, not the model, was the wait.'),
  'speed.commits': e(
    'Show how long writes to the record take.',
    'A histogram: each column is a range of commit times in milliseconds (the last one is “500 and over”), its height how many commits fell in it. One fsync (a disk sync) a frame, as the panel’s heading says.',
    'Every write waits for the disk. A heavy right tail means a slow or busy disk, which slows every turn.'),
  'speed.benches': e(
    'Show whether each of the speed promises has held, run after run.',
    'One small chart per bench (start, clean stop, crash and restart, binary swap, a plain turn, frames a plain turn (its writes)): each run’s 95th percentile, with the gate’s limit and the README’s budget as lines; a failed run is a triangle.',
    'A run near or over its line means a change made something slower. The gate refuses it, so this shows how close to the edge each promise runs.'),

  // ---- Benchmarks
  'bench.yourwork': e(
    'Say which model your own turns need, measured on your own past work.',
    'One row per model and effort your turns ran at: how many turns and what they cost, the turns you checked (you corrected their routing), and, once the nightly sampler has replayed some one level down the routing table, how many a judge called the same or better, with the lowest match rate that holds at the stated confidence and the dollars moving the row down would have saved. The last line is the replays’ own cost against its day cap.',
    'It is a yardstick, not a switch: nothing here moves routing. Read it before you cheapen a profile, and when a row is expensive and keeps matching one level down, ask whether that work needs the dearer model.'),
  'bench.frontier': e(
    'Show where Theseus sits among the harnesses it was measured against.',
    'Each point is a harness in one run on one task set, on the two properties you pick (each with its better direction). The points joined by the line are the frontier: none beats them on both. Dimmed points are beaten. Click a point for its report.',
    'A harness on the frontier is not beaten on those two measures. Use it to see the trade: more accuracy for more cost or time.'),
  'bench.runs': e(
    'List every benchmark run that was published, newest first.',
    'One row per run with its date and headline numbers. Click one to read its report whole.',
    'It is the record behind the frontier: open a run to see how a number was measured.'),
  'bench.differs': e(
    'Say what differs between the harnesses compared on this page.',
    'A note on the comparison: the settings, models and tools that differ between the harnesses.',
    'A comparison is fair only when you know what was held equal. Read this before reading the chart as a ranking.'),
  'benchrun.report': e(
    'Read a benchmark report whole.',
    'The report’s sections, tables and figures. Each figure has a chart and a table toggle; the table is the figure’s own numbers.',
    'It is the evidence for the frontier’s points, with how the run was done.'),
  'benchrun.data': e(
    'Show the data file a report was made from.',
    'The run’s machine-readable results as published, shown whole.',
    'Use it to check a figure in the report, or to reuse the numbers.'),
  'benchrun.trials': e(
    'List the run’s trials, one row each.',
    'One row per trial: the harness, the task, its outcome and cost.',
    'A single surprising row often explains a surprising average.'),

  // ---- Judgment
  'judgment.main': e(
    'Show how Jev, the judge inside the loop, is doing, check by check.',
    'One row per check (a named, versioned judgment such as loop.v3 or classify.v6): its level (shadow = Jev answers but nothing acts on it; live = Theseus acts on the answer) and version, its calls and cost, and the 50th and 95th-percentile time per class of work. Under the ontology check’s row, one line counts its judgments, the ones that acted (filed a category or attached a project), the ones that only asked, and the writes you took back, with the undo rate over the acts.',
    'A check in shadow is being tested before it can act. Slow or costly judgments are paid for on every turn they run in.'),
  'judgment.log': e(
    'List the judgments Jev made, so you can find and read one.',
    'One row per judgment: its check, conversation, question and result, newest first. Filter by check, conversation or time; “N of M+” says more matched than were counted.',
    'It is the record of Jev’s calls. Read the ones you disagree with and label them.'),
  'judgment.one': e(
    'Read one judgment whole: what was asked, and how sure Jev was.',
    'The judgment’s state as fields, and each answer as a probability bar; buttons let you label it right or wrong.',
    'Your labels teach the learning loop which calls were right. A confident wrong answer is the most useful to mark.'),
  'judgment.ladder': e(
    'See how far each of Jev’s checks is trusted (watching only, or acting), and move it up or back.',
    'One row per check (e.g. loop.v3 decides when to nudge an unfinished turn; classify.v6 sorts each message). Its badge says its level: shadow = Jev answers but nothing acts on it; live = Theseus acts on the answer. The rules under it are its safety limits (e.g. how many labels a day). Promote moves it one level up; Roll back moves it down at once.',
    'A check only starts steering Theseus once it has proved itself in shadow. If one starts making bad calls, roll it back immediately; its earlier level is restored.'),
  'judgment.versions': e(
    'Show the versions the learning loop wrote for each check.',
    'One lineage per check; pick any two versions to see what differs. Buttons promote or reject one.',
    'The loop proposes changes to its own judgment; none acts until you promote it.'),
  'judgment.learning': e(
    'Show what the learning loop found.',
    'A report by date: what it labelled, learned and proposed. Pick a date for the report. The ontology check’s block has a line of its own for that day: its judgments, acts, confirms and undos, and the undo rate per kind.',
    'It is where to review the loop’s work before it changes how a check judges.'),
  'judgment.notices': e(
    'Show the notices Jev sent after a call it was sure was risky.',
    'One row per notice: when, the tool, and the reasons with Jev’s probability; the session is a link. The pill says whether notices are on, paused or off.',
    'A notice is Jev saying an open call looked risky, and you can label it. Too many, or too few, say the judgment needs tuning.'),

  // ---- Systems
  'systems.daemon': e(
    'Show the daemon’s own state in one place.',
    'Name, version and protocol; uptime; sessions and turns; the model and its profile; the ledger’s rows; provider errors; total spend; the catalog version; the turns held against the admission ceiling; and the tokens used, split into input, cache and output.',
    'Read it first when something seems wrong: is this the build you think it is, how long has it been up, and is anything held or erroring?'),
  'systems.kernel': e(
    'Show the durable kernel’s counts.',
    'Whether it is accepting turns or held; the admission ceiling and the turns held; executions and actions by state; completions that matched no action; lingering wrappers; the per-session spend limit; and the steps of kernel startup with their times.',
    'Held turns mean the ceiling is full and new ones queue. Quarantined completions are results that matched nothing and are never guessed into place: a count above zero is worth looking at.'),
  'systems.laststart': e(
    'Show the last start’s phases.',
    'Each bar is a start phase measured from process start, on a log axis of milliseconds. Phases before serving are in the accent; later ones are grey.',
    'The daemon promises to answer fast after it starts. A long phase is startup work that should have moved after serving.'),
  'systems.config': e(
    'Show which config the daemon is running on, and whether it has taken the latest.',
    'The source (a file or a vault note) and its reference, the state, what the start was served from, when it was confirmed, and any restart onto a changed note.',
    'If the vault’s note did not load, the daemon keeps serving from its copy. “held” here says so, so you know an edit has not taken.'),
  'systems.secrets': e(
    'Show whether the daemon has the secrets it needs, by name only.',
    'The state, the method and rounds, and one pill per secret: green is ready, amber still resolving, red failed with the reason below. Values are never shown.',
    'Whatever needs a failed secret waits and never runs without it. A red pill is the usual cause of a provider that will not answer.'),
  'systems.children': e(
    'Show the processes the daemon started and whether they are cleaned up.',
    'Whether it is the subreaper; wrappers running and lingering; orphans and owned children; zombies; and how many wrappers and orphans have been reaped.',
    'Zombies or lingering wrappers that keep growing mean jobs are not being cleaned up, and will eventually crowd the machine.'),
  'systems.broker': e(
    'Show which secret is handed to which program or tool.',
    'One row per grant: who receives it, how (kind and variable), the secret’s name, its posture (confirm asks first), and how many times it has been used.',
    'A secret handed to more places than you expect widens what a mistake could reach. Grants come from the config.'),
  'systems.binding': e(
    'Show a chat binding’s connection and traffic.',
    'Its state; the bot and the servers it is in; when it connected and its latency; messages in, out and edits; interactions, ignored and errors; the outbox’s pending, sent and refused; each bound place with who may drive it; and the recent traffic.',
    'A binding that is down means nothing reaches you from that place. Errors, a growing outbox, or a place that is not mention-only where it should be are the things to check.'),
  'systems.approval': e(
    'Say where an approval can be answered, and show the recent ones.',
    'The rule: an answer counts only from a private place. Then the recent approval rows, and any tool tightened at run time with who did it and when.',
    'An approval asked where nobody private can answer waits for ever. Refused rows mean someone answered from a place that does not count.'),
  'systems.contextfiles': e(
    'Show the files that make up what every session is told first.',
    'The system-level files every session gets, and the persona in play with its files, or the personas defined when none is in play.',
    'They are put in front of the model on every turn, so a large one costs tokens every time and a wrong one changes every answer.'),
  'systems.profiles': e(
    'Show the model profiles, and which is live.',
    'One row per profile: its provider and model, its largest output, and whether it has a system prompt. The live one is marked; “make live” switches to another.',
    'New turns use the live profile, so switching it changes cost and quality at once.'),
  'systems.catalog': e(
    'Show every model Theseus knows, with its limits and prices.',
    'One row per model: its provider, context window and largest output, then US dollars per million tokens for input, output and the cache (read, write, and write for an hour), and whether it thinks. The table scrolls sideways when the card is narrow.',
    'Cost estimates and the money gate use these prices. A wrong price means a wrong budget.'),
  'systems.web': e(
    'Show whom the web UI has turned away.',
    'The refusals since the daemon started, by kind, whether the development origin is open and how many pages it served.',
    'An open development origin lets another page talk to the daemon: close it when you are not developing.'),
  'systems.binary': e(
    'Warn when jobs can write the daemon’s own program.',
    'A loud card appears only when the program file is writable by a job.',
    'If a job can replace the binary, the next start runs whatever it wrote. Fix the permission.'),
  'systems.disk': e(
    'Show whether the disk has room, and what the last sweep did.',
    'Free space against the warning and the floor below which new jobs are refused; and what the last sweep of the jobs’ raw output removed and kept, by reason.',
    'A full disk stops new work. Make room before it reaches the floor.'),
  'systems.extensions': e(
    'Show the extensions the model wrote and you approved.',
    'One row per extension with its manifest, digest, files, tests, who approved it, its calls and errors, and Revoke.',
    'Extensions run code the model wrote. Revoke any you do not recognise.'),
  'systems.hands': e(
    'Show the AWS hands, the workers it runs there.',
    'One row per group and a cell per hand coloured by state, with its cost against its cap.',
    'A hand near its cap, or one in a fault colour, is spending or failing out of sight.'),
  'systems.rpc': e(
    'Query the daemon by hand.',
    'Pick a read-only method, give its parameters as JSON and browse the answer.',
    'It is the same protocol the CLI uses, for checking what a view is built on.'),
  'systems.selfchanges': e(
    'Show what Theseus changed about itself.',
    'The kill switch’s state with a Halt button, then the newest changes with what, why, the numbers and an undo.',
    'Self-changes are the riskiest thing Theseus does. Halt stops them; only the owner can resume.'),
  'systems.startphases': e(
    'Show what each start phase found, and how much of the start nothing names.',
    'Serving time after the process started, any time between phases that no phase names, then one row per phase: when it began, how long it took and what it found.',
    'A slow start with an unnamed gap has an unnamed cause. Phases marked “after serving” do not delay answering.'),
  'systems.aws': e(
    'Show each AWS account Theseus can reach and whether it is safe to use.',
    'Per account: its state, who the account’s STS says it is, when it was checked, its region, requests and failures, its hands and hourly spend against the cap, and its durability (what is shipped off the machine).',
    'An account’s key is checked after serving: until it is, no call of that account signs. A failing durability line means the store is not being shipped off the machine.'),
  'systems.crash': e(
    'Say whether the store came through the last crash.',
    'A line for the history check, and for any crash file found. It is plain text, loud when a frame was corrupt.',
    'After a crash this says whether the record is intact, which is what everything else rests on.'),

  // ---- Ontology and People
  'ontology.kinds': e(
    'Say what kinds of classification Theseus keeps about its sessions.',
    'One row per kind: its name, its basis (given, or worked out), who assigns it, how many a session can have, its parent, its precedence, its rule and version, who added it, and a description. The table scrolls sideways when it is wide.',
    'Kinds are the dimensions the ontology sorts sessions by. A kind’s rule and precedence decide which category wins when more than one fits.'),
  'ontology.categories': e(
    'Show the category tree, and how many sessions are in each category.',
    'A tree: each category with its count of sessions, the origin that made it and, for a category a machine made, its confidence; at a large import’s size it starts folded at the roots. The origin buttons keep what one origin made, with the rows above it dimmed so a match shows where it hangs; unknown is the categories the ledger has no row for. Click one to read or edit its guidance beside it. The selected category and the origins picked are kept in the address.',
    'A session’s next compile takes guidance from the categories it is in. An overgrown tree, or a session in the wrong category, changes what it is told.'),
  'ontology.guidance': e(
    'Read, and change, the guidance a category gives to the sessions in it.',
    'The category’s guidance text. Saving shows exactly what will be sent and asks you first; the write is judged by the core like any other.',
    'Guidance is put in front of the model for sessions in this category. Changing it changes how all of them behave, from their next compile.'),
  'ontology.topicadd': e(
    'Add a new topic to the ontology.',
    'Give a name and where in the tree it goes. It shows what it will send and asks first.',
    'A topic is a place for sessions and notes to be filed. Add one when the existing topics keep fitting badly.'),
  'ontology.personas': e(
    'List the personas: who can answer a message, and the state of each one’s soul.',
    'One row per persona: its name, emoji and card, the default mark, and its soul as live, awaiting its soul, or over its cap with its tokens. Edit its soul opens a box that replaces the file (the old one is kept beside it); make default sets the one Jev’s “none” engages; retire takes it away. Each asks first.',
    'A persona’s soul sits in every DM’s cached persona layer, so it is kept small. Only you, from a private place, can write one, and a soul over the cap is refused with its count.'),
  'ontology.personaadd': e(
    'Add a persona by its key.',
    'Give a key, and optionally a name, an emoji, a card and a soul. With no soul the persona awaits one: it is listed and never picked, and you are asked for the soul once.',
    'Jev picks a persona per message from the cards of those with a soul. A key may not be none or prior: they are the question’s own options.'),
  'ontology.kindadd': e(
    'Add a new kind of classification to the ontology, such as expertise or culture.',
    'Give a name (a lowercase letter, then letters, digits, _ or -), and say who may assign it, how many a session holds, where it nests, its precedence and rule, and up to five examples. A fault shows under its field, in the words the daemon would refuse it in. The confirm shows the exact params it will send.',
    'A kind is a dimension the ontology sorts sessions by, and Jev can only file under the kinds the table lists. A new one is interpreted, so it needs no code; it cannot be deleted, only retired once nothing holds it.'),
  'ontology.growth': e(
    'Show how fast the ontology grows, and who is growing it.',
    'A column a day for 90 days, stacked by the origin that made the categories (you, the import, Jev, the sweep, the dream), a line for kinds added, and a ring on a day when a write made then was later taken back. The tip gives each day’s counts.',
    'Jev, the sweep and the dream write here on their own. A chart that climbs with rings on it says the machines are making categories you then undo.'),
  'ontology.minted': e(
    'List what Jev, the sweep and the dream made, with a way to take each back.',
    'One row per category a machine made, newest first: its origin, its confidence, the session it filed, when, and the judgment that made it (a link). Undo sends ontology.undo for that write after showing you its words; a taken-back category is struck through. A write that made several categories is undone whole.',
    'An undo restores the earlier member lists and retires the category, and is labelled wrong in the learning ledger, which is how the check learns what you did not want.'),
  'ontology.people': e(
    'List the people Theseus knows, so a message can be traced to a person.',
    'One row per person with their handles (the names they use in each place). Search by handle; click a person for their page.',
    'Who a message is from decides whose guidance and history apply. Two rows for one person split what Theseus knows about them.'),
  'ontology.person': e(
    'Read one person’s page: their handles, their sessions, and what they do.',
    'Their handles, the sessions they are in, and a role description of what they do and own. Merge folds another person’s entry into this one.',
    'Merge duplicates here, so their sessions and handles are one person’s. The description holds role facts, never opinions.'),
  'ontology.personadd': e(
    'Add a person to Theseus’s list of people.',
    'A name and a handle. It shows what it will send and asks first.',
    'A person needs an entry before their sessions can be grouped under them.'),
  'ontology.proposals': e(
    'Review the people and topics Jev proposes from the text it has read.',
    'One row per proposed person (or topic) with one accept and one reject; select-all accepts everything shown. A note says how many are hidden by your exclusions.',
    'Nothing is added to the ontology until you accept it.'),

  // ---- Context and Books
  'context.filters': e(
    'Narrow the imported episodes to the ones you mean.',
    'Search text, then groups to pick from: source, place, sensitivity, shelf and import, each value with how many episodes it holds; the month and topic you pick show as well. “Clear all” resets.',
    'The import can hold many thousands of episodes. Filters, kept in the address, let you share the exact view you are looking at.'),
  'context.episodes': e(
    'List the imported episodes, so you can read what Theseus can recall from the past.',
    'One row per episode: title, source, when it happened and its topics. Sort by newest, oldest or longest; a page at a time. Click a row to open it.',
    'Recall reads these episodes as testimony. Check here what is in the import.'),
  'context.topics': e(
    'Show the topics the imported episodes fall under.',
    'Each topic with how many episodes it holds, as a tree. Click a topic to filter the list.',
    'It shows what the past is about, and where much of it is unsorted.'),
  'context.asof': e(
    'Show when the imported episodes happened.',
    'Across is months; each column’s height is the episodes that began that month, on a square-root scale so small months stay visible (linear is in the header). 2y, 5y and all set the window. A dashed line is a long run of empty months. Episodes dated before 2000 are almost certainly bad import timestamps: they are counted in the undated chip and the table, not drawn. Click a month to filter the list to it.',
    'A gap is a period the import did not cover, so recall has nothing from then. The undated chip keeps the oldest episodes findable: click it to list them.'),
  'context.episode': e(
    'Read one imported episode: where it came from, what it says and how it was labelled.',
    'Its provenance, its summary and its messages, a page at a time.',
    'It is the evidence behind a recall: check that what Theseus remembers is what was said.'),
  'context.standing': e(
    'Show what the owner has told Theseus to hold to, and let them take it back.',
    'One group a kind: orders are followed, preferences honoured, facts known. Each record has its scope (everywhere, a session, a place, or a surface such as the terminal), when it began, where it came from, and how many compiles of its scope carried it. Revoke ends it at the next turn.',
    'These ride every prompt of their scope, so a stale one costs tokens and shapes every answer; a surface’s records ride only that surface’s turns.'),
  'context.card': e(
    'Show what Theseus proposes to add to the owner’s card from their own history, and let them answer.',
    'Each proposal is one question: a short fact or preference, how many of the imported episodes it rests on, and Keep, Edit or Not this. Keep writes a standing record; Not this is remembered, so those sources are never proposed again; an unanswered one becomes Not this after a while. At most a few dozen wait at once, and the job that makes them has a daily spend line.',
    'Nothing is added without an answer, so the card holds what the owner chose; what they decline is a label for the next proposals.'),
  'context.books': e(
    'Say plainly what exists today (shelves) and what does not yet (books).',
    'A note in two parts. Shelves, today: the imported conversations are sorted onto seven shelves (dictionary, encyclopedia, cookbook, standing procedures, diary, casebook, register) by the import\u2019s guess, and the count says how many have a shelf. Written books, not yet: a book is what Theseus will write from a shelf; none exists, and they are planned for Theseus 3.0.0.',
    'It keeps anyone from reading the shelves as finished books. Until Theseus writes books, recall reads the imported conversations directly, not a written book.'),
  'context.hints': e(
    'Show how many episodes the import put on each shelf.',
    'One bar per shelf, its width the number of episodes; the table says what each shelf holds. Click a bar to list its episodes.',
    'The shelf is the import’s guess, not a written book. A large “unsorted” share means the import could not place them.'),
  'context.pick': e(
    'Pick a session whose turn you want to look into.',
    'A list of sessions; choosing one opens its turns.',
    'It is where to start when you ask why a turn answered as it did.'),
  'context.turn': e(
    'Show what one turn put in front of the model, and why.',
    'The turn’s request in its parts with their tokens against the model’s window, how each was compiled, and why each recalled note was recalled.',
    'If the model missed something it should have known, this says whether it was in front of it or never recalled.'),
  'context.anatomy': e(
    'Show how much of the model’s window a turn used, and on what.',
    'One bar split into the request’s parts, each part’s width its tokens, against the model’s window. A tip names each part.',
    'A part that is too large crowds out the rest. The biggest segment is the first to cut.'),
  'context.parts': e(
    'List every part of the turn’s request.',
    'One row per part (the system block, guidance, tools, recall, messages) with its tokens and what it was.',
    'It names exactly what the model saw, and what each part cost.'),
  'context.recall': e(
    'Show what memory brought into this turn, and why.',
    'One card per recall: the notes it found, and the reason each matched.',
    'A poor recall brings in irrelevant notes. The reason tells you whether the query or the notes are at fault.'),
  'context.ask': e(
    'Ask the memory index a question, as recall would.',
    'Type a query; the answer lists the notes the index returns for it, with their scores.',
    'It lets you test what Theseus would remember before it matters.'),
  'books.chart': e(
    'Show the shelves of imported conversations and how many episodes each holds.',
    'One bar per shelf, its width the share of episodes, with the first-to-last span of each; the table has the same rows. Click a shelf to list its episodes. These are shelves; written books are planned for Theseus 3.0.0 and are not built.',
    'It shows which shelf is large and which is thin, and how far back each reaches.'),
  'books.book': e(
    'List one shelf’s episodes, newest first.',
    'One row per episode; filter by topic, source and place from the shelf’s own facets; a page at a time.',
    'It lets you read a shelf from its newest end, and find an episode by where it came from.'),
  'books.episode': e(
    'Read one imported episode on its shelf.',
    'Its summary, labels and messages.',
    'It is the original conversation, so you can check a fact against what was said.'),

  // ---- the session deck
  'deck.transcript': e(
    'Show the session’s conversation as it happens, turn by turn.',
    'Each turn with its messages, tool calls and results, in order; the transcript streams live and a turn opens in the inspector.',
    'It is the first place to look when a session did something you did not expect.'),
  'deck.draft': e(
    'Write the first message of a new session.',
    'Type the message and send it; the session opens with it.',
    'A new session has its own history and budget, so a fresh task starts clean.'),
}

export const explainerOf = (id: string): Explainer | undefined => EXPLAINERS[id]
