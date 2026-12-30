package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;

import com.destroystokyo.paper.entity.ai.GoalType;
import com.destroystokyo.paper.entity.ai.VanillaGoal;
import java.util.EnumSet;
import org.junit.jupiter.api.Test;

/** Строки {@code mob goals} из Rust становятся целями с ключами {@code VanillaGoal}. */
final class MobGoalsTest {
    @Test
    void namesVanillaGoals() {
        var stroll = MobGoalsImpl.vanilla("0 5 1 1 water_avoiding_random_stroll");
        assertEquals((Object) VanillaGoal.WATER_AVOIDING_RANDOM_STROLL, stroll.getKey());
        assertEquals(EnumSet.of(GoalType.MOVE), stroll.getTypes());
        var look = MobGoalsImpl.vanilla("0 7 3 0 random_look_around");
        assertEquals(EnumSet.of(GoalType.MOVE, GoalType.LOOK), look.getTypes());
        var target = MobGoalsImpl.vanilla("1 0 8 0 nearest_attackable");
        assertEquals((Object) VanillaGoal.NEAREST_ATTACKABLE, target.getKey());
        assertEquals(EnumSet.of(GoalType.TARGET), target.getTypes());
        assertEquals(EnumSet.of(GoalType.UNKNOWN_BEHAVIOR),
                MobGoalsImpl.vanilla("0 1 0 0 creeper_custom").getTypes());
    }
}
