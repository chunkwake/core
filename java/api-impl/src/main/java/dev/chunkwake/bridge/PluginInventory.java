package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import net.kyori.adventure.text.Component;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.entity.HumanEntity;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.ItemStack;

/**
 * {@link Inventory} из {@code Bukkit.createInventory}: слоты хранит Rust
 * (запросы {@code inv new|get|set}), окно открывает {@code Player.openInventory}.
 */
final class PluginInventory extends InventoryBase {
    /** Слабые ссылки: меню, которое плагин забыл, освобождает и слоты в Rust. */
    private static final Map<Integer, java.lang.ref.WeakReference<PluginInventory>> BY_ID = new ConcurrentHashMap<>();
    private static final java.lang.ref.Cleaner CLEANER = java.lang.ref.Cleaner.create();

    final Inventory api = Stub.of(Inventory.class, this);
    final int id;
    final int size;
    final InventoryType type;
    final InventoryHolder holder;
    final Component title;
    final List<HumanEntity> viewers = new ArrayList<>();
    private int maxStack = 99;

    private PluginInventory(int id, int size, InventoryType type, InventoryHolder holder, Component title) {
        this.id = id;
        this.size = size;
        this.type = type;
        this.holder = holder;
        this.title = title;
        this.mirrors = new SlotMirrors(size, new SlotMirrors.Port() {
            @Override public String read(int slot) {
                String[] l = lines();
                return slot < l.length ? l[slot] : "-";
            }

            @Override public void write(int slot, String line) {
                Bridge.world("inv set " + id + " " + slot + " " + line);
            }
        });
    }

    private final SlotMirrors mirrors;

    static Inventory create(InventoryHolder holder, InventoryType type, int size, Component title) {
        String kind = switch (type) {
            case HOPPER -> "hopper";
            case DISPENSER, DROPPER -> "dispenser";
            case CHEST, ENDER_CHEST, BARREL, SHULKER_BOX -> "chest";
            default -> throw new UnsupportedOperationException("chunkwake: createInventory " + type);
        };
        if (kind.equals("chest") && (size <= 0 || size > 54 || size % 9 != 0)) {
            throw new IllegalArgumentException("Size for custom inventory must be a multiple of 9 between 9 and 54 slots (got " + size + ")");
        }
        String r = Bridge.world("inv new " + size + " " + kind);
        if (r.isEmpty()) {
            throw new IllegalArgumentException("chunkwake: bad inventory " + type + " " + size);
        }
        if (title == null) {
            title = Component.translatable(switch (type) {
                case HOPPER -> "container.hopper";
                case DISPENSER -> "container.dispenser";
                case DROPPER -> "container.dropper";
                case ENDER_CHEST -> "container.enderchest";
                case BARREL -> "container.barrel";
                case SHULKER_BOX -> "container.shulkerBox";
                default -> size == 54 ? "container.chestDouble" : "container.chest";
            });
        }
        PluginInventory inv = new PluginInventory(Integer.parseInt(r.trim()), size, type, holder, title);
        int id = inv.id;
        BY_ID.put(id, new java.lang.ref.WeakReference<>(inv));
        CLEANER.register(inv, () -> {
            BY_ID.remove(id);
            Bridge.world("inv free " + id);
        });
        return inv.api;
    }

    /** Окно с инвентарём игрока: пять рядов поверх его настоящих слотов. */
    static PluginInventory of(PlayerImpl owner) {
        int id = Integer.parseInt(Bridge.world("inv player " + owner.id).trim());
        return new PluginInventory(id, 45, InventoryType.PLAYER, owner.api, Component.translatable("container.inventory"));
    }

    /** Сундук Края игрока: слоты общие с его сессией. */
    static PluginInventory ender(java.util.UUID player, InventoryHolder holder) {
        String id = Bridge.world("inv ender " + player).trim();
        if (id.isEmpty()) {
            return null;
        }
        PluginInventory inv = new PluginInventory(Integer.parseInt(id), 27, InventoryType.ENDER_CHEST, holder,
                Component.translatable("container.enderchest"));
        BY_ID.put(inv.id, new java.lang.ref.WeakReference<>(inv));
        return inv;
    }

    static PluginInventory get(int id) {
        var ref = BY_ID.get(id);
        return ref == null ? null : ref.get();
    }

    private String[] lines() {
        return Bridge.world("inv get " + id).split("\n", -1);
    }

    public int getSize() { return size; }
    public InventoryType getType() { return type; }
    public InventoryHolder getHolder() { return holder; }
    public InventoryHolder getHolder(boolean useSnapshot) { return holder; }
    public List<HumanEntity> getViewers() { return new ArrayList<>(viewers); }
    public int getMaxStackSize() { return maxStack; }
    public void setMaxStackSize(int size) { maxStack = size; }
    public Location getLocation() { return null; }

    public ItemStack getItem(int index) {
        if (index < 0 || index >= size) {
            throw new ArrayIndexOutOfBoundsException(index);
        }
        String[] l = lines();
        return index < l.length ? mirrors.get(index, l[index]) : null;
    }

    public void setItem(int index, ItemStack item) {
        if (index < 0 || index >= size) {
            throw new ArrayIndexOutOfBoundsException(index);
        }
        String line = StackImpl.line(item);
        mirrors.detach(index);
        Bridge.world("inv set " + id + " " + index + " " + (line == null ? "-" : line));
    }

    public ItemStack[] getContents() {
        String[] l = lines();
        ItemStack[] out = new ItemStack[size];
        for (int i = 0; i < size && i < l.length; i++) {
            out[i] = mirrors.get(i, l[i]);
        }
        return out;
    }

    public ItemStack[] getStorageContents() { return getContents(); }

    public void setContents(ItemStack[] items) {
        if (items.length > size) {
            throw new IllegalArgumentException("Invalid inventory size (" + items.length + "); expected " + size + " or less");
        }
        for (int i = 0; i < size; i++) {
            setItem(i, i < items.length ? items[i] : null);
        }
    }

    public void setStorageContents(ItemStack[] items) { setContents(items); }

    public void clear() {
        for (int i = 0; i < size; i++) {
            setItem(i, null);
        }
    }

    public int close() {
        int n = viewers.size();
        for (HumanEntity h : new ArrayList<>(viewers)) {
            h.closeInventory();
        }
        return n;
    }
}
