package dev.chunkwake.bridge;

import io.papermc.paper.event.block.VaultChangeStateEvent;
import java.util.ArrayList;
import java.util.List;
import org.bukkit.block.Block;
import org.bukkit.block.data.type.Vault;
import org.bukkit.entity.Entity;
import org.bukkit.event.block.BlockDispenseLootEvent;
import org.bukkit.event.block.VaultDisplayItemEvent;
import org.bukkit.event.entity.TrialSpawnerSpawnEvent;
import org.bukkit.inventory.ItemStack;

/**
 * События таблицы {@link EventTable}: испытательные спавнеры и хранилища
 * (номера 445–459, {@code live::Event}; сторона Rust — {@code trial_blocks.rs}).
 */
final class TrialEventTable {
    private TrialEventTable() {}

    static void register() {
        // 445: `токен x y z` → `c`.
        EventTable.on(445, c -> {
            Entity entity = c.entity(0);
            return entity != null && c.block(1).getState(false) instanceof org.bukkit.block.TrialSpawner spawner
                    ? c.cancel(new TrialSpawnerSpawnEvent(entity, spawner)) : "";
        }, TrialSpawnerSpawnEvent.getHandlerList());
        // 446: `x y z uuid|- было станет` → `c`.
        EventTable.on(446, c -> c.cancel(new VaultChangeStateEvent(c.block(0), c.player(c.f(3)),
                c.of(Upper.class, 4).state(), c.of(Upper.class, 5).state())),
                VaultChangeStateEvent.getHandlerList());
        // 447: `x y z`, ниже стопка → `c` или `i` со стопкой.
        EventTable.on(447, c -> {
            VaultDisplayItemEvent e = new VaultDisplayItemEvent(c.block(0), c.stackOrAir(1));
            if (c.call(e)) {
                return "c";
            }
            ItemStack item = e.getDisplayItem();
            String now = EventTable.line(item);
            return now.equals(EventTable.line(c.stackOrAir(1))) ? "" : "i\n" + now;
        }, VaultDisplayItemEvent.getHandlerList());
        // 448: `x y z uuid|- таблица`, ниже стопки → `c` или `i` со стопками.
        EventTable.on(448, c -> {
            List<ItemStack> loot = new ArrayList<>();
            for (int i = 1; i < c.lines(); i++) {
                loot.add(c.stackOrAir(i));
            }
            Block block = c.block(0);
            BlockDispenseLootEvent e = new BlockDispenseLootEvent(c.player(c.f(3)), block, loot,
                    TileNbt.lootTable(c.f(4)));
            if (c.call(e)) {
                return "c";
            }
            List<ItemStack> now = e.getDispensedLoot();
            boolean same = now.size() == c.lines() - 1;
            for (int i = 0; same && i < now.size(); i++) {
                same = EventTable.line(now.get(i)).equals(c.line(i + 1));
            }
            if (same) {
                return "";
            }
            StringBuilder out = new StringBuilder("i");
            for (ItemStack s : now) {
                out.append('\n').append(EventTable.line(s));
            }
            return out.toString();
        }, BlockDispenseLootEvent.getHandlerList());
    }

    /** Имена состояний из свойства блока {@code vault_state}. */
    private enum Upper {
        inactive, active, unlocking, ejecting;

        Vault.State state() {
            return Vault.State.values()[ordinal()];
        }
    }
}
