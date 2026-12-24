package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import org.bukkit.Location;
import org.bukkit.entity.HumanEntity;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.ItemStack;

/** Инвентарь непоставленного блока: стопки лежат в его снимке ({@code Items}), мира за ним нет. */
final class SnapshotInventory extends InventoryBase {
    final Inventory api;
    private final BlockSnapshots.Tile tile;
    private final InventoryType type;
    private final ItemStack[] slots;
    private int maxStack = 99;

    SnapshotInventory(BlockSnapshots.Tile tile, InventoryType type, Class<?> iface) {
        this.tile = tile;
        this.type = type;
        this.slots = new ItemStack[type.getDefaultSize()];
        if (tile.nbt().get("Items") instanceof List<?> items) {
            for (Object o : items) {
                int slot = ((Map<?, ?>) o).get("Slot") instanceof Number n ? n.byteValue() & 255 : 0;
                if (slot < slots.length) {
                    ItemStack stack = TileNbt.item(o);
                    slots[slot] = stack.isEmpty() ? null : stack;
                }
            }
        }
        this.api = (Inventory) Stub.of(iface, this);
    }

    /** {@code ContainerHelper.saveAllItems}. */
    List<Object> items() {
        List<Object> out = new ArrayList<>();
        for (int i = 0; i < slots.length; i++) {
            Map<String, Object> item = TileNbt.item(slots[i]);
            if (item != null) {
                item.put("Slot", (byte) i);
                out.add(item);
            }
        }
        return out;
    }

    public int getSize() { return slots.length; }
    public int getMaxStackSize() { return maxStack; }
    public void setMaxStackSize(int max) { maxStack = max; }
    public InventoryType getType() { return type; }
    public Location getLocation() { return null; }
    public InventoryHolder getHolder() { return (InventoryHolder) tile.api(); }
    public InventoryHolder getHolder(boolean useSnapshot) { return getHolder(); }
    public List<HumanEntity> getViewers() { return new ArrayList<>(); }
    public int close() { return 0; }

    /** Живая стопка, как {@code CraftItemStack.asCraftMirror}: правка видна в снимке. */
    public ItemStack getItem(int index) {
        ItemStack stack = slots[index];
        return stack == null || stack.isEmpty() ? null : stack;
    }

    public void setItem(int index, ItemStack item) {
        slots[index] = item == null || item.isEmpty() ? null : item.clone();
    }

    public ItemStack[] getContents() {
        ItemStack[] out = new ItemStack[slots.length];
        for (int i = 0; i < out.length; i++) {
            out[i] = getItem(i);
        }
        return out;
    }

    public void setContents(ItemStack[] contents) {
        if (contents.length > slots.length) {
            throw new IllegalArgumentException("Invalid inventory size (" + contents.length + "); expected "
                    + slots.length + " or less");
        }
        for (int i = 0; i < slots.length; i++) {
            setItem(i, i < contents.length ? contents[i] : null);
        }
    }

    public void setStorageContents(ItemStack[] contents) { setContents(contents); }

    public void clear() { java.util.Arrays.fill(slots, null); }

    // --- печь и варочная стойка

    public ItemStack getSmelting() { return getItem(0); }
    public void setSmelting(ItemStack item) { setItem(0, item); }
    public ItemStack getFuel() { return getItem(type == InventoryType.BREWING ? 4 : 1); }
    public void setFuel(ItemStack item) { setItem(type == InventoryType.BREWING ? 4 : 1, item); }
    public ItemStack getResult() { return getItem(2); }
    public void setResult(ItemStack item) { setItem(2, item); }
    public ItemStack getIngredient() { return getItem(3); }
    public void setIngredient(ItemStack item) { setItem(3, item); }
}
