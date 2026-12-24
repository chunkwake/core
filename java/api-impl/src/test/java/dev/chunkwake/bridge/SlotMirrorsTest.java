package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertSame;

import org.bukkit.inventory.ItemStack;
import org.junit.jupiter.api.Test;

class SlotMirrorsTest {
    private final String[] slots = {"minecraft:stone 10", "-"};
    private int writes;
    private final SlotMirrors mirrors = new SlotMirrors(2, new SlotMirrors.Port() {
        @Override public String read(int slot) { return slots[slot]; }
        @Override public void write(int slot, String line) { slots[slot] = line; writes++; }
    });

    private ItemStack get(int slot) {
        return mirrors.get(slot, slots[slot]);
    }

    @Test
    void editsReachTheSlot() {
        ItemStack hand = get(0);
        assertSame(hand, get(0));
        hand.setAmount(7);
        assertEquals("minecraft:stone 7", slots[0]);
        hand.setAmount(6);
        assertEquals("minecraft:stone 6", slots[0]);
        assertSame(hand, get(0));
        assertNull(get(1));
    }

    @Test
    void zeroEmptiesTheSlot() {
        get(0).setAmount(0);
        assertEquals("-", slots[0]);
        assertNull(get(0));
    }

    /** Старая ссылка не возвращает предмет, которого в слоте уже нет. */
    @Test
    void staleReferencesAreDead() {
        ItemStack replaced = get(0);
        slots[0] = "-";
        replaced.setAmount(64);
        assertEquals("-", slots[0]);

        slots[0] = "minecraft:dirt 3";
        ItemStack detached = get(0);
        mirrors.detach(0);
        detached.setAmount(64);
        assertEquals("minecraft:dirt 3", slots[0]);
        assertEquals(0, writes);
    }

    @Test
    void clonesAreFree() {
        get(0).clone().setAmount(1);
        assertEquals("minecraft:stone 10", slots[0]);
    }
}
