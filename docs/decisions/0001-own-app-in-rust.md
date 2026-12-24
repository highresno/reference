# 0001: Our own app in Rust, drawn on the GPU

Date: 2026-12-24
Status: Accepted

## Context
The owner wants a fast board for hundreds of pictures, GIFs, videos and vector files, with keys like Create. RizRef (MIT/Apache) could have been the start.

## Decision
Built from scratch in Rust with egui and wgpu.

## Why
RizRef has 61,000 lines with its own interface code and lacks video, vector files and dragging out, which is most of what is asked for. Changing it would be more work than writing the board, and harder to keep up. A web based app draws many large videos and pictures slower and cannot put vector formats on the clipboard as freely.
