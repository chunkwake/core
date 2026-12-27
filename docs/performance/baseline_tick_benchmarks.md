# Baseline Performance Testing Plan

## Goal
Establish performance baseline for tick benchmarks using `-j 4` with ≥10 runs, then compare after fixes.

## Requirements
- Use `CHUNKWAKE_DATA=target\release\generated\26.4.1` environment variable
- Run `cargo run -p chunkwake-net --bin tick --release -j 4` 
- Execute ≥10 times to collect baseline metrics
- Document results in a table format

## Current Status
The compilation error is fixed, but I need to verify the benchmarks can run.