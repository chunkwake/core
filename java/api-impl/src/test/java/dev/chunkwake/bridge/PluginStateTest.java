package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;

import com.destroystokyo.paper.entity.villager.Reputation;
import com.destroystokyo.paper.entity.villager.ReputationType;
import io.papermc.paper.entity.RemovalReason;
import java.util.Map;
import java.util.UUID;
import org.bukkit.entity.memory.MemoryKey;
import org.bukkit.event.entity.EntityRemoveEvent;
import org.junit.jupiter.api.Test;

class PluginStateTest {
    @Test
    void removalCauseMapsToReason() {
        assertEquals(RemovalReason.KILLED, PluginState.reason(EntityRemoveEvent.Cause.DEATH));
        assertEquals(RemovalReason.UNLOADED_TO_CHUNK, PluginState.reason(EntityRemoveEvent.Cause.UNLOAD));
        assertEquals(RemovalReason.DISCARDED, PluginState.reason(EntityRemoveEvent.Cause.PLUGIN));
        assertEquals(RemovalReason.DISCARDED, PluginState.reason(null));
    }

    @Test
    void memorySurvivesUnloadButNotDeath() {
        UUID id = UUID.randomUUID();
        PluginState.memory(id, MemoryKey.DANCING, true);
        PluginState.removed(id, EntityRemoveEvent.Cause.UNLOAD);
        assertEquals(true, PluginState.memory(id, MemoryKey.DANCING));
        PluginState.removed(id, EntityRemoveEvent.Cause.DEATH);
        assertNull(PluginState.memory(id, MemoryKey.DANCING));
    }

    @Test
    void cookieAnswerCompletesOnlyItsOwnKey() {
        UUID player = UUID.randomUUID();
        var a = PluginState.awaitCookie(player, "test:a");
        var b = PluginState.awaitCookie(player, "test:b");
        PluginState.cookie(player, "test:a", "0aff");
        assertArrayEquals(new byte[] {10, -1}, a.join());
        assertFalse(b.isDone());
        PluginState.cookie(player, "test:b", "-");
        assertNull(b.join());
    }

    @Test
    void gossipsNameEveryTypeSoUnsetOnesAreCleared() {
        var list = SpeciesExtras.Townsfolk.gossips(
                Map.of(new UUID(1, 2), new Reputation(Map.of(ReputationType.TRADING, 4))));
        assertEquals(ReputationType.values().length, list.size());
        for (var entry : list) {
            assertEquals(entry.get("Type").equals("trading") ? 4 : 0, entry.get("Value"));
            assertArrayEquals(new int[] {0, 1, 0, 2}, (int[]) entry.get("Target"));
        }
    }
}
