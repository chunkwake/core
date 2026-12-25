package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.bukkit.Location;
import org.bukkit.entity.HumanEntity;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.ItemStack;

/**
 * Инвентарь блоков с одной стопкой в своём ключе ({@code item}, {@code RecordItem},
 * {@code Book}) и полки ({@code Items}): стопки лежат в NBT блок-сущности.
 */
final class NbtInventory extends InventoryBase {
    final Inventory api;
    private final BlockSnapshots.Tile tile;
    private final InventoryType type;
    /** Ключ одной стопки; {@code null} — список {@code Items}. */
    private final String key;

    private NbtInventory(BlockSnapshots.Tile tile, InventoryType type, Class<?> iface, String key) {
        this.tile = tile;
        this.type = type;
        this.key = key;
        this.api = (Inventory) Stub.of(iface, this);
    }

    static Inventory of(BlockSnapshots.Tile tile, InventoryType type, Class<?> iface, String key) {
        return new NbtInventory(tile, type, iface, key).api;
    }

    /** Живой инвентарь: отдельное состояние того же блока, пишущее сразу. */
    static Inventory live(BlockSnapshots.Tile tile, BlockSnapshots.Tile copy, InventoryType type, Class<?> iface,
            String key) {
        if (tile.block == null) {
            return of(tile, type, iface, key);
        }
        copy.block = tile.block;
        copy.live = true;
        return of(copy, type, iface, key);
    }

    public int getSize() { return key == null ? 3 : 1; }
    public int getMaxStackSize() { return key == null ? 99 : 1; }
    public InventoryType getType() { return type; }
    public Location getLocation() { return tile.block == null ? null : tile.block.getLocation(); }
    public InventoryHolder getHolder() { return (InventoryHolder) tile.api(); }
    public InventoryHolder getHolder(boolean useSnapshot) { return getHolder(); }
    public List<HumanEntity> getViewers() { return new ArrayList<>(); }
    public int close() { return 0; }

    private Object stored(int index) {
        if (key != null) {
            return tile.nbt().get(key);
        }
        if (tile.nbt().get("Items") instanceof List<?> items) {
            for (Object o : items) {
                if (o instanceof Map<?, ?> m && m.get("Slot") instanceof Number n && n.intValue() == index) {
                    return o;
                }
            }
        }
        return null;
    }

    public ItemStack getItem(int index) {
        java.util.Objects.checkIndex(index, getSize());
        Object value = stored(index);
        ItemStack stack = value == null ? null : TileNbt.item(value);
        return stack == null || stack.isEmpty() ? null : stack;
    }

    public void setItem(int index, ItemStack item) {
        java.util.Objects.checkIndex(index, getSize());
        Map<String, Object> nbt = item == null || item.isEmpty() ? null : TileNbt.item(item);
        if (key != null) {
            tile.put(key, nbt);
            return;
        }
        List<Object> out = new ArrayList<>();
        if (tile.nbt().get("Items") instanceof List<?> items) {
            for (Object o : items) {
                if (o instanceof Map<?, ?> m && !(m.get("Slot") instanceof Number n && n.intValue() == index)) {
                    out.add(o);
                }
            }
        }
        if (nbt != null) {
            Map<String, Object> slot = new LinkedHashMap<>(nbt);
            slot.put("Slot", (byte) index);
            out.add(slot);
        }
        tile.put("Items", out);
    }

    public ItemStack[] getContents() {
        ItemStack[] out = new ItemStack[getSize()];
        for (int i = 0; i < out.length; i++) {
            out[i] = getItem(i);
        }
        return out;
    }

    public void setContents(ItemStack[] contents) {
        com.google.common.base.Preconditions.checkArgument(contents.length <= getSize(), "Invalid inventory size");
        for (int i = 0; i < getSize(); i++) {
            setItem(i, i < contents.length ? contents[i] : null);
        }
    }

    public void setStorageContents(ItemStack[] contents) { setContents(contents); }

    public void clear() { setContents(new ItemStack[0]); }

    // --- именные методы

    public ItemStack getRecord() { return getItem(0); }
    public void setRecord(ItemStack item) { setItem(0, item); }
    public ItemStack getItem() { return getItem(0); }
    public void setItem(ItemStack item) { setItem(0, item); }
    public ItemStack getBook() { return getItem(0); }
    public void setBook(ItemStack item) { setItem(0, item); }
}
