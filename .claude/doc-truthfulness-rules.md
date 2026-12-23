# Documentation truthfulness rules

This file governs what a documentation sentence or doc comment may claim. It covers prose under `docs/`, README text and Rust doc comments.

## 1. A citation supports the claim as worded

The cited source must say what the sentence says, within the scope those words cover. A citation for a nearby fact does not support the claim.

Broken: "The solver is unconditionally stable [paper]", where the paper shows stability only for the linear case.

## 2. Verify non-obvious claims against the enforcing code

A claim about behaviour, limits or defaults is checked against the code that enforces it before it is written. Reading another document's description of that code does not count.

Broken: "The undo log keeps 200 entries", copied from a design note, when the constant in the code is 100.

## 3. Enumerate an absolute before writing it

Before writing "always", "never", "all", "only", "every" or "no X", list the cases the word covers and confirm each one. If one case cannot be confirmed, the word does not go in.

Broken: "Every command is recorded by the undo log", written without checking the commands that change only the view.

## 4. Re-check existing prose with the same skepticism as new text

Prose already in a file is re-read with the same skepticism when it is touched or relied on. Its age is not evidence that it is true.

Broken: extending a paragraph that says "lengths are stored as 32-bit values" without checking that the type is still 32-bit.

## 5. A passing presence gate is not evidence the documentation is correct

The documentation-presence lints (a doc comment on every item, a usage example on every documented function) prove only that text exists. A green run says nothing about whether the text is true.

Broken: reporting "the docs are verified" because the documentation build passed.

## Use by agents

Pass this file's path to every implementer and reviewer whose task writes or checks documentation.
