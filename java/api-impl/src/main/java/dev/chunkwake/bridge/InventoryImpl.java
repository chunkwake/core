package dev.chunkwake.bridge;

import org.bukkit.Material;
import org.bukkit.entity.HumanEntity;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.PlayerInventory;

/**
 * {@link PlayerInventory} игрока: читает зеркало Rust-сессии, изменения шлёт командами.
 * Индексы Bukkit: 0–8 хотбар, 9–35 основной, 36–39 ботинки..шлем, 40 вторая рука.
 */
final class InventoryImpl extends InventoryBase {
    static final int SIZE = 41, STORAGE = 36, BOOTS = 36, LEGGINGS = 37, CHESTPLATE = 38, HELMET = 39, OFFHAND = 40;

    final PlayerInventory api = Stub.of(PlayerInventory.class, this);
    private final PlayerImpl player;

    InventoryImpl(PlayerImpl player) {
        this.player = player;
    }

    private final SlotMirrors mirrors = new SlotMirrors(SIZE, new SlotMirrors.Port() {
        @Override public String read(int slot) { return player.state().slot(slot); }
        @Override public void write(int slot, String line) { player.control("slot " + slot + " " + line); }
    });

    private ItemStack slot(int index) {
        return mirrors.get(index, player.state().slot(index));
    }

    public int getSize() { return SIZE; }
    public InventoryType getType() { return InventoryType.PLAYER; }
    public HumanEntity getHolder() { return player.api; }
    /** `PlayerInventory.getViewers`: свой инвентарь видит только владелец. */
    public java.util.List<HumanEntity> getViewers() { return java.util.List.of(player.api); }
    private int maxStack = 99;
    public int getMaxStackSize() { return maxStack; }
    public void setMaxStackSize(int size) { maxStack = size; }
    public org.bukkit.Location getLocation() { return player.api.getLocation(); }
    public HumanEntity getHolder(boolean useSnapshot) { return player.api; }
    public int close() {
        player.api.closeInventory();
        return 1;
    }

    public ItemStack getItem(int index) {
        return slot(index);
    }

    public void setItem(int index, ItemStack item) {
        if (index < 0 || index >= SIZE) {
            throw new ArrayIndexOutOfBoundsException(index);
        }
        String line = StackImpl.line(item);
        mirrors.detach(index);
        player.control("slot " + index + " " + (line == null ? "-" : line));
    }

    public ItemStack[] getContents() {
        PlayerImpl.State state = player.state();
        ItemStack[] out = new ItemStack[SIZE];
        for (int i = 0; i < SIZE; i++) {
            out[i] = mirrors.get(i, state.slot(i));
        }
        return out;
    }

    public ItemStack[] getStorageContents() {
        return range(0, STORAGE);
    }

    public ItemStack[] getArmorContents() {
        return range(BOOTS, HELMET + 1);
    }

    private ItemStack[] range(int from, int to) {
        PlayerImpl.State state = player.state();
        ItemStack[] out = new ItemStack[to - from];
        for (int i = from; i < to; i++) {
            out[i - from] = mirrors.get(i, state.slot(i));
        }
        return out;
    }

    public ItemStack[] getExtraContents() {
        return new ItemStack[] {getItem(OFFHAND)};
    }

    public void setExtraContents(ItemStack[] items) {
        setItem(OFFHAND, items == null || items.length == 0 ? null : items[0]);
    }

    public void setContents(ItemStack[] items) {
        for (int i = 0; i < SIZE; i++) {
            setItem(i, i < items.length ? items[i] : null);
        }
    }

    public void setStorageContents(ItemStack[] items) {
        for (int i = 0; i < STORAGE; i++) {
            setItem(i, i < items.length ? items[i] : null);
        }
    }

    public void clear() {
        ItemStack[] c = getContents();
        for (int i = 0; i < SIZE; i++) {
            if (c[i] != null) setItem(i, null);
        }
    }

    /**
     * Ванильный контракт {@code PlayerInventory}: рука/броня никогда не
     * возвращают null — пустой слот отдаёт {@code AIR} (GriefPrevention
     * вызывает {@code getItemInHand().getType()} и падал на null).
     */
    private static ItemStack airIfEmpty(ItemStack stack) {
        return stack == null ? new StackImpl(Material.AIR, 0) : stack;
    }

    public ItemStack getItemInMainHand() { return airIfEmpty(slot(getHeldItemSlot())); }
    public void setItemInMainHand(ItemStack item) { setItem(getHeldItemSlot(), item); }
    /** Устаревший алиас основной руки (плагины CraftBook/UltimateShop и др.). */
    @Deprecated
    public ItemStack getItemInHand() { return getItemInMainHand(); }
    @Deprecated
    public void setItemInHand(ItemStack item) { setItemInMainHand(item); }
    public ItemStack getItemInOffHand() { return airIfEmpty(slot(OFFHAND)); }
    public ItemStack getItem(org.bukkit.inventory.EquipmentSlot slot) {
        return switch (slot) {
            case HAND -> getItemInMainHand();
            case OFF_HAND -> getItemInOffHand();
            case FEET -> getBoots();
            case LEGS -> getLeggings();
            case CHEST -> getChestplate();
            case HEAD -> getHelmet();
            default -> new StackImpl(Material.AIR, 0);
        };
    }
    public void setItemInOffHand(ItemStack item) { setItem(OFFHAND, item); }

    public void setItem(org.bukkit.inventory.EquipmentSlot slot, ItemStack item) {
        com.google.common.base.Preconditions.checkArgument(slot != null, "slot must not be null");
        switch (slot) {
            case HAND -> setItemInMainHand(item);
            case OFF_HAND -> setItemInOffHand(item);
            case FEET -> setBoots(item);
            case LEGS -> setLeggings(item);
            case CHEST -> setChestplate(item);
            case HEAD -> setHelmet(item);
            default -> throw new IllegalArgumentException("Players have no " + slot + " slot");
        }
    }
    public int getHeldItemSlot() { return player.state().selected(); }

    public void setHeldItemSlot(int slot) {
        if (slot < 0 || slot > 8) {
            throw new IllegalArgumentException("Slot is not between 0 and 8 inclusive");
        }
        player.control("held " + slot);
    }

    public ItemStack getHelmet() { return airIfEmpty(slot(HELMET)); }
    public ItemStack getChestplate() { return airIfEmpty(slot(CHESTPLATE)); }
    public ItemStack getLeggings() { return airIfEmpty(slot(LEGGINGS)); }
    public ItemStack getBoots() { return airIfEmpty(slot(BOOTS)); }
    public void setHelmet(ItemStack s) { setItem(HELMET, s); }
    public void setChestplate(ItemStack s) { setItem(CHESTPLATE, s); }
    public void setLeggings(ItemStack s) { setItem(LEGGINGS, s); }
    public void setBoots(ItemStack s) { setItem(BOOTS, s); }

    /** Порядок Bukkit: ботинки, штаны, нагрудник, шлем. */
    public void setArmorContents(ItemStack[] items) {
        ItemStack[] armor = items == null ? new ItemStack[0] : items;
        setBoots(armor.length > 0 ? armor[0] : null);
        setLeggings(armor.length > 1 ? armor[1] : null);
        setChestplate(armor.length > 2 ? armor[2] : null);
        setHelmet(armor.length > 3 ? armor[3] : null);
    }

    @Override
    public String toString() {
        return "ChunkwakeInventory{" + player.name + "}";
    }
}
