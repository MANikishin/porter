# Porter — usage scenarios (CLI + daemon brainstorm)

**Date:** 2026-11-26
**Status:** brainstorm input — scenarios as told by the author; the design built from it is [2026-11-26-porter-v2-design.md](2026-11-26-porter-v2-design.md)
**Base:** v0.1 (`v0.1.0-node-legacy`, 6bd8acf)

## Product frame (author, 2026-11-26)

Porter is two things at once:

- a **lightweight CLI** that carries out tasks on command;
- a **daemon with a UI** that watches what runs.

Hard constraint: it must **not load the system** while it sits in the background.

Where the logic lives (CLI, a separate daemon, or the windowed app) is not fixed by the author. It is to be chosen from the scenarios below.

## Example setup

Project 1 uses these ports:

| Ports | Purpose | State |
|---|---|---|
| 3000, 3001 | main stand | in use |
| 3002, 3003 | demo stands | used before, now switched off |
| 3015, 3016, 3017 | presentations, prototypes, mockups shown to the client | used for showings |

## Scenario 1 — an agent books ports for a temporary activity

The author works with an AI agent in Project 1. A task needs a **new stand for testing on the client's data with a clean database**.

While working on the task, the agent:

1. reads the port registry;
2. sees which ports are taken and which are free **near the project's ports**;
3. books the free ports for this project **and for this activity**, under a name;
4. uses them for the stand.

The same flow applies to presentations, mockups, prototypes and the like.

**Concern raised by the author:** over time the registry gets cluttered with ports booked for small activities. Agents need a **skill for managing ports for temporary activities** that covers:

- grouping ports by activity;
- releasing them when the activity ends;
- keeping an archive of what each port was used for.

## Scenario 2 — the author opens the Porter UI

In the UI the author:

- sees all projects, each project's ports, and which service inside the project each port belongs to;
- sees what is running, what is stopped, and how much each thing uses;
- starts a service, and stops one **even if it was not started by Porter**;
- sees which services Porter started and which were started from outside;
- sees load (CPU and RAM) **per port and per project**;
- reads logs (as today);
- can, if they choose, open a registry entry and edit it, add a new one, or delete one by hand. **Mostly an AI agent does this, following a dedicated skill.**

## Scenario 3 — an agent looks up what ran on a port

Ports get reused. With many presentations and mockups over time, someone will ask "what did I run on 3016, and when?". The reader of the archive is **the agent, not the author**. The author has not needed this yet, but expects it once ports are reused.

So the archive of a released activity must let an agent:

- find activities by port (and by project and date);
- see when the activity ran and what it served: the presentation, mockup or stand, its folder, and the command;
- bring the same thing back up, if asked.

## Releasing a temporary activity (author, 2026-11-26)

Who releases an activity is a **per-user setting**, because people work differently:

- the author, by hand;
- the agent, at the end of its task;
- the agent, at the start of its next task (it finds leftovers and releases them).

Porter does not decide to release anything by itself.

## How v0.1 covers this today (observations, not decisions)

- **Scenario 1 is done by hand today.** Agents edit the registry file directly, following a rule in the user's agent instructions: they add a service for a temporary stand, then remove it and write a free-text line in `history` (e.g. `7741 — test stand for tickets 3 and 5, booked and released 2026-11-20`). There is no notion of an *activity*: ports of one stand are not grouped, the release is not tied to anything, and history is prose that a program cannot read.
- **Scenario 2 is mostly built.** The daemon already shows projects, services, running/stopped, foreign processes, stop-with-confirmation for foreign processes, and logs. Missing: CPU/RAM per service and per project (it existed only in the deleted Tauri port), and editing the registry from the UI (the UI is read-only now).
- **The example uses tool default ports (3000–3017).** The open-source audience will start from defaults like these. The current user rule forbids default ports, so Porter has to adopt projects already on 3000 instead of rejecting them.

## Key decisions log

| Decision | Choice |
|---|---|
| Product shape | CLI for commands + daemon with UI for watching; must not load the system (author, 2026-11-26) |
| Where the logic lives | Not fixed by the author; chosen from the scenarios (2026-11-26) |
| Registry edits | Mostly by an AI agent through a skill; manual editing in the UI as a fallback (author, 2026-11-26) |
| Who releases an activity | Per-user setting: the author by hand, the agent at the end of its task, or the agent at the start of the next one; Porter on a timer or idle time is not wanted (author, 2026-11-26) |
| Daemon lifetime | Always on, also with the UI closed: it must notice a crashed service right away (Dock badge) and keep holding the services it started across its own restarts; a daemon that lives only while the window is open is rejected (author, 2026-11-26) |
| Runtime | One native binary for CLI and daemon, no Node; the Node daemon of v0.1 made thrifty (A) and a Tauri app as the daemon (C) rejected. The earlier Tauri port was deleted because it was done badly (not ported, not verified, no tests), not because the idea lacked value (author, 2026-11-26) |
| Platforms | macOS, Windows and Linux in the first version; v0.1 was macOS only (author, 2026-11-26) |
| Architecture style | One path per action, no "if the daemon is down, then…" fallbacks or mode switches; stable with no extra moves (author, 2026-11-26) |
| Archive reader | The agent, to find what ran on a reused port; so the archive is structured and searchable by port, not prose (author, 2026-11-26) |

## Open questions

- What an "activity" is in the registry: a named group of services inside a project, or something else.
- How the always-on daemon stays cheap enough to meet "must not load the system".
