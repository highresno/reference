# 0004: Drawings have a history of their own

Date: 2026-12-27
Status: Accepted

## Context
The owner draws on pictures in several rounds and wants to step back in them later, also after the board was closed.

## Decision
A drawing is kept as lines, not pixels, with every step that led to it, in the board file. The undo of the board does not know about lines; an item only says which drawing is its own. Steps are never changed: going back and drawing on starts a new version. The original file is never changed either; a copy with the drawing is a new PNG. Lines are drawn on the processor and kept as textures.

## Why
Undoing a move must not take a drawing made after it. Lines stay sharp when one zooms in, look the same on screen and in a copy, and cost nothing while one pans.
