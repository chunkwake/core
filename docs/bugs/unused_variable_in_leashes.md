# Unused Variable in Leash Knot Removal

## Issue Description

In `crates/net/src/play/leashes.rs`, lines 714-725, there's a variable `unused` that is collected but never actually used for anything meaningful. The code collects IDs of knots that are not used (not in `used` set) and removes them, but the variable name and collection suggest it should be doing something with these IDs.

## Root Cause

The variable `unused` is created as a Vec of knot IDs, but the loop only iterates through it without doing anything with the actual knot objects - it just calls `self.remove_knot(id)`. The collection itself seems redundant since the removal is based on the ID, not on any property of the knot object itself.

## Suggested Fix

The collection of `unused` IDs could be simplified to directly iterate over the filtered knots without creating an intermediate Vec, or the variable could be used for something meaningful.

## Documentation Impact

This should be documented as a minor code quality issue in the leashes module.