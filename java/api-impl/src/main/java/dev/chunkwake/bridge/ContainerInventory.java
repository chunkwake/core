package dev.chunkwake.bridge;

import java.util.Arrays;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.entity.HumanEntity;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.ItemStack;

/**
 * Инвентарь настоящего block entity ({@code Chest/Barrel/Furnace.getInventory()}).
 * Каждый вызов читает/пишет Rust через {@code container ...}; правки сразу попадают
 * в block entity и сохраняются, поэтому следующий open_screen видит их.
 */
final class ContainerInventory extends InventoryBase {
    final Inventory api;
    final Block block;
    private final ContainerStateImpl state;
    private final InventoryType type;
    private final int size;
    private int maxStack = 64;

    ContainerInventory(Block block, ContainerStateImpl state, InventoryType type,
            Class<?> iface) {
        this.block = block;
        this.state = state;
        this.type = type;
        this.size = detectSize(type);
        this.mirrors = new SlotMirrors(size, new SlotMirrors.Port() {
            @Override public String read(int slot) { return request("container get " + pos() + " " + slot); }
            @Override public void write(int slot, String line) {
                requestLarge("container set " + pos() + " " + slot + " " + line);
            }
        });
        this.api = (Inventory) Stub.of(iface, this);
    }

    private final SlotMirrors mirrors;

    /** Инвентари одного контейнера равны, хотя снимок блока каждый раз новый. */
    @Override
    public boolean equals(Object o) {
        return o instanceof ContainerInventory c && c.type == type && c.block.equals(block);
    }

    @Override
    public int hashCode() { return block.hashCode(); }

    private String pos() {
        return block.getX() + " " + block.getY() + " " + block.getZ();
    }

    private String request(String line) {
        return WorldImpl.request(block.getWorld(), line);
    }

    private String requestLarge(String line) {
        return WorldImpl.requestLarge(block.getWorld(), line);
    }

    private static String line(ItemStack stack) {
        String line = StackImpl.line(stack);
        return line == null ? "-" : line;
    }

    private int detectSize(InventoryType type) {
        String data = requestLarge("container slots " + pos());
        if (!data.isEmpty()) {
            int end = data.indexOf('\n');
            try {
                int n = Integer.parseInt((end < 0 ? data : data.substring(0, end)).trim());
                if (n > 0 && n <= 54) {
                    return n;
                }
            } catch (NumberFormatException ignored) {
                // fallback по типу
            }
        }
        int fallback = type.getDefaultSize();
        return fallback > 0 ? fallback : 27;
    }

    private ItemStack[] load() {
        ItemStack[] out = new ItemStack[size];
        String data = requestLarge("container slots " + pos());
        if (data.isEmpty()) {
            return out;
        }
        String[] lines = data.split("\n", -1);
        for (int i = 0; i < size && 1 + i < lines.length; i++) {
            out[i] = mirrors.get(i, lines[1 + i]);
        }
        return out;
    }

    private void store(ItemStack[] contents) {
        StringBuilder out = new StringBuilder("container setall ").append(pos());
        for (int i = 0; i < size; i++) {
            out.append('\n').append(line(contents != null && i < contents.length ? contents[i] : null));
        }
        mirrors.detachAll();
        requestLarge(out.toString());
    }

    public int getSize() { return size; }
    public int getMaxStackSize() { return maxStack; }
    public void setMaxStackSize(int max) { maxStack = Math.max(1, max); }
    public InventoryType getType() { return type; }
    public Location getLocation() { return block.getLocation(); }
    public InventoryHolder getHolder() { return (InventoryHolder) state.api(); }
    public InventoryHolder getHolder(boolean useSnapshot) { return (InventoryHolder) state.api(); }
    public World getWorld() { return block.getWorld(); }

    public ItemStack getItem(int index) {
        if (index < 0 || index >= size) {
            throw new ArrayIndexOutOfBoundsException(index);
        }
        return mirrors.get(index, request("container get " + pos() + " " + index));
    }

    public void setItem(int index, ItemStack item) {
        if (index < 0 || index >= size) {
            throw new ArrayIndexOutOfBoundsException(index);
        }
        String line = line(item);
        mirrors.detach(index);
        requestLarge("container set " + pos() + " " + index + " " + line);
    }

    public ItemStack[] getContents() { return load(); }

    public void setContents(ItemStack[] contents) {
        if (contents != null && contents.length > size) {
            throw new IllegalArgumentException(
                    "Invalid inventory size (" + contents.length + "); expected " + size + " or less");
        }
        store(contents);
    }

    public ItemStack[] getStorageContents() { return getContents(); }
    public void setStorageContents(ItemStack[] contents) { setContents(contents); }

    public void clear() { store(new ItemStack[size]); }
    public List<HumanEntity> getViewers() {
        java.util.List<UUID> ids = viewers();
        if (ids.isEmpty()) {
            return List.of();
        }
        java.util.List<HumanEntity> out = new java.util.ArrayList<>();
        for (org.bukkit.entity.Player player : block.getWorld().getPlayers()) {
            if (ids.contains(player.getUniqueId())) {
                out.add(player);
            }
        }
        return out;
    }

    /** UUID игроков, у которых открыто окно этого блока. */
    private java.util.List<UUID> viewers() {
        String data = request("container viewers " + pos());
        if (data.isBlank()) {
            return java.util.List.of();
        }
        java.util.List<UUID> out = new java.util.ArrayList<>();
        for (String line : data.split("\n")) {
            String text = line.trim();
            if (text.isEmpty()) {
                continue;
            }
            try {
                out.add(UUID.fromString(text));
            } catch (IllegalArgumentException ignored) {
                // битый ответ моста — просто пропускаем
            }
        }
        return out;
    }

    public int close() { return 0; }

    // --- FurnaceInventory ---

    public ItemStack getSmelting() { return getItem(0); }
    public void setSmelting(ItemStack item) { setItem(0, item); }
    public ItemStack getFuel() {
        return getItem(type == InventoryType.BREWING ? 4 : 1);
    }

    public void setFuel(ItemStack item) {
        setItem(type == InventoryType.BREWING ? 4 : 1, item);
    }
    public ItemStack getResult() { return getItem(2); }
    public void setResult(ItemStack item) { setItem(2, item); }
    public boolean isFuel(ItemStack item) { return item != null && !item.getType().isAir(); }
    public boolean canSmelt(ItemStack item) { return item != null && !item.getType().isAir(); }

    // --- BrewerInventory ---

    public ItemStack getIngredient() { return getItem(3); }
    public void setIngredient(ItemStack item) { setItem(3, item); }
}
