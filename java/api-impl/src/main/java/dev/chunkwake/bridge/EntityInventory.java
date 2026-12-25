package dev.chunkwake.bridge;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import org.bukkit.Location;
import org.bukkit.entity.Entity;
import org.bukkit.entity.HumanEntity;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.ItemStack;

/**
 * Инвентарь живой сущности поверх её NBT: верховое животное
 * (0 — седло, 1 — броня или попона, дальше сундук) или житель (восемь слотов).
 */
final class EntityInventory extends InventoryBase {
    /** NBT сущности: чтение и правка отдельных ключей. */
    interface Tags {
        Map<String, Object> read();

        void write(String key, Object value);
    }

    /** У {@code AbstractHorse} и наутилуса слоты седла и брони идут первыми. */
    static final int MOUNT = 2;

    final Inventory api;
    private final Entity holder;
    private final Tags tags;
    private final boolean mount;
    private final SlotMirrors mirrors;
    private int maxStack = 99;

    EntityInventory(Entity holder, Tags tags, boolean mount, Class<?> iface) {
        this.holder = holder;
        this.tags = tags;
        this.mount = mount;
        this.mirrors = new SlotMirrors(mount ? MOUNT + 15 : 8, new SlotMirrors.Port() {
            @Override public String read(int slot) { return line(tags.read(), slot); }
            @Override public void write(int slot, String line) {
                put(slot, line.equals("-") ? null : StackImpl.parse(line));
            }
        });
        this.api = (Inventory) Stub.of(iface, this);
    }

    /** {@code AbstractChestedHorse.getInventoryColumns}, по три слота в столбце. */
    static int chestSlots(Map<String, Object> nbt, boolean llama) {
        if (EntityNbt.num(nbt, "ChestedHorse", 0) == 0) {
            return 0;
        }
        return llama ? 3 * Math.clamp((int) EntityNbt.num(nbt, "cw.llama_strength", 1), 1, 5) : 15;
    }

    public int getSize() {
        return mount ? MOUNT + chestSlots(tags.read(), holder instanceof org.bukkit.entity.Llama) : 8;
    }

    /** NBT стопки в слоте или {@code null}. */
    static Object stored(Map<String, Object> nbt, boolean mount, int slot) {
        if (mount && slot < MOUNT) {
            return nbt.get("equipment") instanceof Map<?, ?> eq ? eq.get(slot == 0 ? "saddle" : "body") : null;
        }
        int index = mount ? slot - MOUNT : slot;
        if (nbt.get(mount ? "Items" : "Inventory") instanceof List<?> items) {
            for (Object o : items) {
                if (o instanceof Map<?, ?> m && m.get("Slot") instanceof Number n && n.intValue() == index) {
                    return m;
                }
            }
        }
        return null;
    }

    private String line(Map<String, Object> nbt, int slot) {
        Object item = stored(nbt, mount, slot);
        String line = item == null ? null : StackImpl.line(TileNbt.item(item));
        return line == null ? "-" : line;
    }

    private void check(int index, int size) {
        if (index < 0 || index >= size) {
            throw new ArrayIndexOutOfBoundsException(index);
        }
    }

    public ItemStack getItem(int index) {
        Map<String, Object> nbt = tags.read();
        check(index, getSize());
        return mirrors.get(index, line(nbt, index));
    }

    public ItemStack[] getContents() {
        Map<String, Object> nbt = tags.read();
        ItemStack[] out = new ItemStack[getSize()];
        for (int i = 0; i < out.length; i++) {
            out[i] = mirrors.get(i, line(nbt, i));
        }
        return out;
    }

    public void setItem(int index, ItemStack item) {
        check(index, getSize());
        mirrors.detach(index);
        put(index, item);
    }

    private void put(int slot, ItemStack item) {
        Map<String, Object> stack = TileNbt.item(item);
        if (mount && slot < MOUNT) {
            // Пустая запись без {@code id} снимает предмет.
            tags.write("equipment", Map.of(slot == 0 ? "saddle" : "body", stack == null ? Map.of() : stack));
            return;
        }
        int index = mount ? slot - MOUNT : slot;
        if (mount) {
            Map<String, Object> entry = stack == null ? new LinkedHashMap<>() : stack;
            entry.put("Slot", (byte) index);
            tags.write("Items", List.of(entry));
            return;
        }
        // Список жителя заменяется целиком.
        List<Object> out = new ArrayList<>();
        Map<String, Object> nbt = tags.read();
        for (int i = 0; i < 8; i++) {
            Object kept = i == index ? stack : stored(nbt, false, i);
            if (kept instanceof Map<?, ?> m) {
                Map<String, Object> entry = new LinkedHashMap<>();
                m.forEach((k, v) -> entry.put((String) k, v));
                entry.put("Slot", (byte) i);
                out.add(entry);
            }
        }
        tags.write("Inventory", out);
    }

    public ItemStack getSaddle() { return getItem(0); }
    public void setSaddle(ItemStack item) { setItem(0, item); }
    public ItemStack getArmor() { return getItem(1); }
    public void setArmor(ItemStack item) { setItem(1, item); }
    public ItemStack getDecor() { return getItem(1); }
    public void setDecor(ItemStack item) { setItem(1, item); }

    public void setContents(ItemStack[] items) {
        int size = getSize();
        if (items.length > size) {
            throw new IllegalArgumentException("Invalid inventory size (" + items.length + "); expected " + size
                    + " or less");
        }
        for (int i = 0; i < size; i++) {
            setItem(i, i < items.length ? items[i] : null);
        }
    }

    public int getMaxStackSize() { return maxStack; }
    public void setMaxStackSize(int max) { maxStack = max; }
    public InventoryType getType() { return InventoryType.CHEST; }
    public Location getLocation() { return holder.getLocation(); }
    public InventoryHolder getHolder() { return (InventoryHolder) holder; }
    public InventoryHolder getHolder(boolean useSnapshot) { return getHolder(); }
    public List<HumanEntity> getViewers() { return new ArrayList<>(); }
    public int close() { return 0; }

    /** Фасет {@code InventoryHolder.getInventory}: один объект на сущность. */
    static final class Holder extends Facet {
        private final Class<?> type;
        private volatile EntityInventory inventory;

        Holder(Ctx c, Class<?> type) {
            super(c);
            this.type = type;
        }

        public Inventory getInventory() {
            EntityInventory own = inventory;
            if (own == null) {
                Entity entity = c.api.get();
                boolean mount = !(entity instanceof org.bukkit.entity.AbstractVillager);
                Class<?> iface = entity instanceof org.bukkit.entity.Llama ? org.bukkit.inventory.LlamaInventory.class
                        : entity instanceof org.bukkit.entity.Horse ? org.bukkit.inventory.HorseInventory.class
                        : entity instanceof org.bukkit.entity.AbstractNautilus
                                ? org.bukkit.inventory.ArmoredSaddledMountInventory.class
                        : mount ? org.bukkit.inventory.AbstractHorseInventory.class : Inventory.class;
                own = new EntityInventory(entity, new Tags() {
                    @Override public Map<String, Object> read() { return nbt.read(); }
                    @Override public void write(String key, Object value) { nbt.write(key, value); }
                }, mount, iface);
                inventory = own;
            }
            return own.api;
        }
    }
}
