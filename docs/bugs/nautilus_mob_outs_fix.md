# Nautilus Mob Outs Compilation Fix

## Issue Description

The `apply_mob_outs` function in `crates/net/src/play/mobs.rs` had a non-exhaustive match on the `mb::goals::Out` enum. Two new variants were added to the enum in `crates/net/src/mobs/goals.rs` but were not handled in the match statement:

1. `NautilusChargeSound { species }` (line 196)
2. `NautilusChargeHit { attacker, victim, player, from, yaw, damage }` (line 198)

These variants are pushed to `m.out` in `crates/net/src/mobs/nautilus.rs` (lines 174, 211) during nautilus charge attack sequences, but the compiler complained with error E0004 about non-exhaustive patterns at line 11634.

## Root Cause

The match statement in `apply_mob_outs` was missing arms for the two new `NautilusCharge*` variants, causing compilation to fail.

## Fix Applied

Added two match arms in `apply_mob_outs`:

1. **NautilusChargeSound**: Play the nautilus charge sound at the mob's position
   - Uses `minecraft:entity.nautilus.charge` sound
   - Uses `sound_source(species)` for appropriate pitch
   - Uses `mob_pitch(false)` for normal pitch

2. **NautilusChargeHit**: Deal damage to the victim using existing `mob_strike` method
   - Converts attacker and victim UUIDs to `Uuid` types
   - Gets the species of the current mob (the attacker)
   - Calls `self.mob_strike(species, attacker, victim, from, damage)` to handle damage logic

## Verification

The fix compiles without errors and allows the chunkwake-net crate to build successfully.