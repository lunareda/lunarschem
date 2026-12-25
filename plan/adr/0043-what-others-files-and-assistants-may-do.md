# ADR 0043: What the files of others and assistants may do

Status: Accepted (owner, 2026-12-25). Builds on the fixes in [`review-0.1.0-fixes.md`](../review-0.1.0-fixes.md).

## Context
A sheet, a library or a workspace can come from anyone, and an assistant can be talked into things by a text it reads. What they
could not do was listed in several places. Each list missed something: files outside the project, secrets in the environment,
programs started from a deck.

## Decision
1. **Lists say what is allowed, not what is refused.** What is new or was forgotten stays with the user.
2. **An assistant** may ask for any edit, since an edit waits for the user's yes. Of the other commands it may use those named in
   `changes/assistant.rs`, whether they come as a call, in a batch, in a proposal or from a script.
3. **Tcl in a sheet or a project file** reads files of the project, its libraries and the PDK, and only the variables that say
   where those are. It runs as soon as a sheet is drawn, so there is no moment to ask. The start-up file of a project
   (`xschemrc`) can also run scripts from elsewhere, and read variables that hold no secret.
4. **A deck** may use the ngspice commands named in `sim/deck/safety.rs`. That holds for every file that goes with it, and for lines
   that start with `*#`, which ngspice runs too.
5. **A digital block** of an untrusted workspace is built only when its names, defines and code cannot reach the shell or files
   outside the run folder.
6. **Moved and hidden labels** are kept in `.sch` files as the property `ferroschem_labels`. xschem keeps and ignores it.
7. **Long commands from the control channel** (simulation, checks, digital runs) run beside the window. Their result is dropped
   when the document they were for is gone.

## Consequences
- A deck with a command that is not on the list is refused, with its name and line. A new command is one entry in the list.
- A sheet that reads a file from elsewhere with `tcleval` shows an error. The folder can be added as a library.
