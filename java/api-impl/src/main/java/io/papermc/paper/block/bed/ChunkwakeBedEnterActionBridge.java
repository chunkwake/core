package io.papermc.paper.block.bed;

import net.kyori.adventure.text.Component;

/** Константы {@code BedEnterProblem}: сообщения как в {@code Player$BedSleepingProblem}. */
public final class ChunkwakeBedEnterActionBridge implements BedEnterActionBridge {
    private record Problem(String key) implements BedEnterProblem {
        @Override
        public Component errorMessage() {
            return key == null ? null : Component.translatable(key);
        }
    }

    @Override
    public BedEnterProblem createTooFarAwayProblem() {
        return new Problem("block.minecraft.bed.too_far_away");
    }

    @Override
    public BedEnterProblem createObstructedProblem() {
        return new Problem("block.minecraft.bed.obstructed");
    }

    @Override
    public BedEnterProblem createNotSafeProblem() {
        return new Problem("block.minecraft.bed.not_safe");
    }

    @Override
    public BedEnterProblem createExplosionProblem() {
        return new Problem(null);
    }

    @Override
    public BedEnterProblem createOtherProblem() {
        return new Problem(null);
    }
}
