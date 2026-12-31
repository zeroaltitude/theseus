# An answer at once (build 314)

The owner writes while a turn of his conversation works. He reads words that answer him within seconds, whatever the turn does:
a tool, a long think, the highest effort. The turn goes on unharmed.

## What was wrong

A turn hears a message at its next loop boundary (`turn/steer_step.rs`). [No call holds the
conversation](no-call-holds-the-conversation.md) took the calls out of the way. Two things were left.

- **The model's own thinking is a wait.** Half of the model calls in the owner's conversations took under 7 s, nine of ten under
  21 s, the longest 73 s, and he had words only when one of them wrote some.
- **The note was a request.** It asked the turn to answer now, and the turn could pass over it: once for more than a minute, over
  two notes. Where a report came in at the same boundary, words about the report settled it, and his question had no answer.

## What happens now

His message gets **a call of its own**, beside the turn (`turn/beside_step.rs`). It makes no turn, and it runs no tool.

1. It goes on from the turn's own latest request, word for word, with his message after it. The provider reads the whole of it from
   its cache, so on a conversation of 130,000 tokens it costs a few cents and begins to answer in a second or two.
2. It is asked at a low level (where the model takes a level for one message), for his words alone, in one to three sentences. It is
   told what the turn is doing now, so "what are you doing?" has a true answer.
3. Its first line, which nobody reads, is `DONE` (his message is answered whole), `MORE` (the work still owes him something) or
   `NONE` (it was thanks or an "ok": nothing is posted).
4. The words are posted as a reply to his message (`kind: "answer"` in the outbox), with a footer of their own (`theseus_protocol::beside`):
   the profile and model that wrote them, the call's cost, `still working, 12m so far`, and the turn's inspect link. The turn
   is told of them at its next boundary: his message, the answer as the turn's own words, and a line of the harness that says he has read it and what is still owed.

| When | What is so |
|---|---|
| **two messages of his** | are answered one after the other, the second call knowing the first answer. |
| **the turn reaches its boundary while the call runs** | it waits for the call (20 s at the most), so it never goes on without knowing what he read. |
| **the turn ends while the call runs** | the call comes to its end first (20 s at the most): the message's own turn may think for long. |
| **the turn ends without taking the message** | the message opens a turn of its own, as ever, with the answer in front of it. That turn does what is still owed; with nothing to do or tell it writes "Nothing to add.", which nobody reads: not in a place, not in a stream, not in history. |
| **another message's turn begins before its own** | it is offered to that turn too, and answered beside it (`joined_or_admitted`). Before, it waited that whole turn unheard. |
| **the message is an instruction** | it is always read by a turn that has its tools, whatever the call's first line said. |
| **the call fails, is late, or is refused** (a spend limit, the day's ceiling, a stop) | nothing is posted, and the turn answers: the note quotes his words and says that words about anything else do not answer them. |
| **his message opens a turn together with reports or results** | the same line keeps the two apart. |
| **the turn would stop** | every message of his that it took in is looked at. Where nothing was written to him since, he is owed words, and the turn is asked for them. Where something was, but no call beside the turn answered the message, only the turn can tell whether those words did: it is shown his message once more (and with it the one that opened the turn), and answers it or has nothing to add. |

**Once, or not at all.** The words are posted, booked, kept on record and put in the message's slot in one step
(`crate::at_once::AtOnce`). A turn that has taken the message closes the slot, and an answer that comes later is not posted. So he
never reads two answers of which the turn knows one.

**What he has read is not lost.** The record (`crate::answered`) holds his message and its answer from the frame that posts it to the
frame that writes both into the conversation. Where the daemon was killed between the two, or the message's request went away, the
session's next turn writes them. The same message brought again finds its answer. Brought
again with others as one message, it stays among them in his order, and the turn is told which of his words had that answer. History shows them meanwhile, so the terminal and
the web page have the answer as soon as Discord has.

## Who is answered so

The owner's typed words, in a place of his own. Not a voice call (it answers by voice), not a shared place, and nobody else: they join
the turn as they did.

## How long he waits

Measured on a rig with the real daemon, 40 conversations at once and a stand-in model and tools that take as long as the live ones
do: the model's calls half under 7 s, one in twenty 60 s; the tools up to 25 s; the call beside a turn 2.7 to 7.7 s, as measured on
the real API. The time is from his message to the first words in his place that answer it.

| | messages | half within | nine of ten within | longest |
|---|---|---|---|---|
| **before** | 240 | 16.3 s | 52.5 s | 173.5 s |
| **now** | 240 | 5.0 s | 7.7 s | 9.9 s |

The stand-in for "before" always answers him at the first call that has his message. A real model did not, so the live waits were longer.

## What it costs

One call for each message he sends into a running turn, in the kernel's books as any other (`purpose: "answer_beside"`), and one row,
`turn.answered_beside`, with the time from his message to the answer, the model's own time and the cost.
