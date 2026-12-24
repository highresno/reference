# 0002: A board is one file with everything in it

Date: 2026-12-24
Status: Accepted

## Context
Boards lie in project folders and move with them. Files from the web have no other home.

## Decision
`.refboard` is an SQLite file holding the original files untouched. Videos over 100 MB are linked instead. Work happens in a local copy; saving swaps the project file in one step and keeps five backups.

## Why
Nothing goes missing when a source moves, the originals come out as they went in, and a crash or a network drive cannot leave half a file.
