# 0003: ffmpeg beside the app for video

Date: 2026-12-24
Status: Accepted

## Context
Files from the web come in every video format.

## Decision
ffmpeg.exe (LGPL build) lies next to the app and runs as its own process. GIF, WebP and APNG are read in the app.

## Why
It reads everything, a broken file cannot take the app down, and the licence stays clear of the app. The cost is about 140 MB on disk.
