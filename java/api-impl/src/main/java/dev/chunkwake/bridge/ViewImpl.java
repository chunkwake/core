package dev.chunkwake.bridge;

import java.util.List;
import net.kyori.adventure.text.Component;
import org.bukkit.entity.HumanEntity;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.event.inventory.InventoryType.SlotType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.ItemStack;

/**
 * {@link InventoryView}: верх — окно (инвентарь плагина или блока), низ — инвентарь игрока.
 * Сырые слоты как у клиента: сначала верх, затем 27 основных и 9 хотбара.
 */
class ViewImpl {
    final InventoryView api;
    /** Окно, созданное {@code MenuType}, но ещё не показанное. */
    Runnable opener;
    org.bukkit.inventory.Merchant merchant;
    private final PlayerImpl player;
    private final Inventory top;
    private final InventoryType type;
    private final Component title;
    /** Реальный верх окна для синхронизации слотов на open/close. */
    final BlockTop blockTop;
    /** Снимок клика: что было в нажатом слоте и на курсоре. */
    private int clicked = Integer.MIN_VALUE;
    private ItemStack current;
    private ItemStack cursor;

    ViewImpl(PlayerImpl player, Inventory top, InventoryType type, Component title) {
        this(player, top, type, title, null);
    }

    ViewImpl(PlayerImpl player, Inventory top, InventoryType type, Component title,
            BlockTop blockTop) {
        this.player = player;
        this.top = top;
        this.type = type;
        this.title = title;
        this.blockTop = blockTop;
        this.api = Stub.of(face(type, top), this);
    }

    /** {@code AnvilView}, {@code MerchantView}… — только вместе с их инвентарём. */
    private static Class<? extends InventoryView> face(InventoryType type, Inventory top) {
        return switch (top) {
            case org.bukkit.inventory.AnvilInventory i -> org.bukkit.inventory.view.AnvilView.class;
            case org.bukkit.inventory.EnchantingInventory i -> org.bukkit.inventory.view.EnchantmentView.class;
            case org.bukkit.inventory.LoomInventory i -> org.bukkit.inventory.view.LoomView.class;
            case org.bukkit.inventory.StonecutterInventory i -> org.bukkit.inventory.view.StonecutterView.class;
            case org.bukkit.inventory.MerchantInventory i -> org.bukkit.inventory.view.MerchantView.class;
            case org.bukkit.inventory.FurnaceInventory i -> org.bukkit.inventory.view.FurnaceView.class;
            case org.bukkit.inventory.BrewerInventory i -> org.bukkit.inventory.view.BrewingStandView.class;
            case org.bukkit.inventory.BeaconInventory i -> org.bukkit.inventory.view.BeaconView.class;
            case null, default -> InventoryView.class;
        };
    }

    public org.bukkit.inventory.Merchant getMerchant() { return merchant; }

    ViewImpl clicked(int raw, ItemStack current, ItemStack cursor) {
        this.clicked = raw;
        this.current = current;
        this.cursor = cursor;
        if (current instanceof StackImpl stack) {
            // `event.getCurrentItem()` — зеркало слота, пока событие идёт.
            stack.onChange(changed -> {
                if (this.current == changed) {
                    Inventory inv = getInventory(raw);
                    if (inv != null) {
                        inv.setItem(convertSlot(raw), changed);
                    }
                }
            });
        }
        return this;
    }

    /** Событие клика отработало: его предметы больше не управляют окном. */
    void clickDone() {
        if (current instanceof StackImpl stack) {
            stack.onChange(null);
        }
        clicked = Integer.MIN_VALUE;
    }

    /** Верхний инвентарь окна: содержимое контейнера, а не пустышка. */
    static Inventory blockTop(PlayerImpl p, InventoryType type, int size) {
        return Stub.of(Inventory.class, new BlockTop(p, type, new ItemStack[size], null, ""));
    }

    /** Верхний инвентарь с настоящими предметами, позицией и типом блока. */
    static Inventory blockTop(PlayerImpl p, InventoryType type, ItemStack[] items,
            org.bukkit.Location location, String holderName) {
        return blockTop(new BlockTop(p, type, items, location, holderName));
    }

    /** Прокси верхнего инвентаря; impl остаётся доступен для синхронизации. */
    static Inventory blockTop(BlockTop impl) {
        // `CraftItemEvent`/`SmithItemEvent.getInventory()` приводят тип.
        Class<? extends Inventory> face = switch (impl.type) {
            case CRAFTING, WORKBENCH -> org.bukkit.inventory.CraftingInventory.class;
            case SMITHING -> org.bukkit.inventory.SmithingInventory.class;
            case ANVIL -> org.bukkit.inventory.AnvilInventory.class;
            case ENCHANTING -> org.bukkit.inventory.EnchantingInventory.class;
            case GRINDSTONE -> org.bukkit.inventory.GrindstoneInventory.class;
            case LOOM -> org.bukkit.inventory.LoomInventory.class;
            case CARTOGRAPHY -> org.bukkit.inventory.CartographyInventory.class;
            case STONECUTTER -> org.bukkit.inventory.StonecutterInventory.class;
            case MERCHANT -> org.bukkit.inventory.MerchantInventory.class;
            case FURNACE, BLAST_FURNACE, SMOKER -> org.bukkit.inventory.FurnaceInventory.class;
            case BREWING -> org.bukkit.inventory.BrewerInventory.class;
            case BEACON -> org.bukkit.inventory.BeaconInventory.class;
            default -> Inventory.class;
        };
        Inventory inventory = Stub.of(face, impl);
        impl.self = inventory;
        return inventory;
    }

    /**
     * Инвентарь контейнера для {@code InventoryOpenEvent}. Плагины (ChestSort)
     * читают {@code getContents()}, сортируют и вызывают {@code setContents()};
     * Rust получает изменённые слоты в ответе события.
     */
    /** Идёт событие окна (открытие, клик, закрытие): слоты меняет его ответ. */
    static final ThreadLocal<Boolean> IN_EVENT = new ThreadLocal<>();

    static class BlockTop {
        private final PlayerImpl p;
        private final InventoryType type;
        private final ItemStack[] items;
        private final org.bukkit.Location location;
        private final String holderName;
        private Inventory self;
        private org.bukkit.inventory.InventoryHolder holder;

        BlockTop(PlayerImpl p, InventoryType type, ItemStack[] items,
                org.bukkit.Location location, String holderName) {
            this.p = p;
            this.type = type;
            this.items = items;
            this.location = location;
            this.holderName = holderName;
        }

        /** Станок без своего хранилища: содержимое живёт только в окне. */
        boolean isStation() {
            return switch (type) {
                case WORKBENCH, ENCHANTING, ANVIL, GRINDSTONE, LOOM, SMITHING, STONECUTTER, CARTOGRAPHY, MERCHANT -> true;
                default -> false;
            };
        }

        public int getSize() { return items.length; }
        public InventoryType getType() { return type; }
        /** Ячейка результата: у верстака нулевая, у остальных последняя. */
        private int resultSlot() {
            return switch (type) {
                case SMITHING, LOOM -> 3;
                case ANVIL, GRINDSTONE, CARTOGRAPHY, FURNACE, BLAST_FURNACE, SMOKER -> 2;
                case STONECUTTER -> 1;
                default -> 0;
            };
        }
        public ItemStack getResult() { return getItem(resultSlot()); }
        public void setResult(ItemStack s) { setItem(resultSlot(), s); }
        // Именованные ячейки печи, стойки, стола зачарования и маяка.
        public ItemStack getSmelting() { return getItem(0); }
        public void setSmelting(ItemStack s) { setItem(0, s); }
        public ItemStack getFuel() { return getItem(type == InventoryType.BREWING ? 4 : 1); }
        public void setFuel(ItemStack s) { setItem(type == InventoryType.BREWING ? 4 : 1, s); }
        public ItemStack getIngredient() { return getItem(3); }
        public void setIngredient(ItemStack s) { setItem(3, s); }
        public ItemStack getItem() { return getItem(0); }
        public void setItem(ItemStack s) { setItem(0, s); }
        public ItemStack getSecondary() { return getItem(1); }
        public void setSecondary(ItemStack s) { setItem(1, s); }
        org.bukkit.inventory.Merchant merchant;
        public org.bukkit.inventory.Merchant getMerchant() { return merchant; }
        public ItemStack[] getMatrix() {
            refresh();
            return java.util.Arrays.copyOfRange(items, Math.min(1, items.length), items.length);
        }
        public void setMatrix(ItemStack[] matrix) {
            for (int i = 1; i < items.length; i++) {
                setItem(i, i - 1 < matrix.length ? matrix[i - 1] : null);
            }
        }
        public org.bukkit.inventory.Recipe getRecipe() { return Recipes.matching(getMatrix()); }
        public org.bukkit.inventory.InventoryHolder getHolder() {
            if (type == InventoryType.CRAFTING) {
                return p.api;
            }
            if (holder == null) {
                holder = makeHolder();
            }
            return holder;
        }
        public org.bukkit.inventory.InventoryHolder getHolder(boolean useSnapshot) {
            return getHolder();
        }
        public List<HumanEntity> getViewers() { return List.of(p.api); }
        /** Строки, из которых собран {@link #items}: повторный разбор не нужен. */
        private String seen = "";

        /**
         * Вне событий окна содержимое станка держит сессия игрока: берём
         * свежее. Внутри события работает снимок, его правки вернутся ответом.
         */
        private void refresh() {
            if (p == null || IN_EVENT.get() != null) {
                return;
            }
            String now = Bridge.world("top " + p.id + " " + items.length);
            if (now.isEmpty() || now.equals(seen)) {
                return;
            }
            String[] lines = now.split("\n", -1);
            if (lines.length != items.length) {
                return;
            }
            seen = now;
            for (int i = 0; i < lines.length; i++) {
                setLine(i, lines[i]);
            }
        }

        private void put(int i, ItemStack s) {
            items[i] = s == null || s.getType().isAir() ? null : s;
            if (p != null && IN_EVENT.get() == null) {
                seen = "";
                p.control("top " + i + " " + line(i));
            }
        }

        public ItemStack getItem(int i) {
            refresh();
            return i >= 0 && i < items.length ? items[i] : null;
        }
        public void setItem(int i, ItemStack s) {
            if (i >= 0 && i < items.length) {
                put(i, s);
            }
        }
        public ItemStack[] getContents() {
            refresh();
            return items.clone();
        }
        public void setContents(ItemStack[] contents) {
            for (int i = 0; i < items.length; i++) {
                put(i, contents != null && i < contents.length ? contents[i] : null);
            }
        }
        public ItemStack[] getStorageContents() { return getContents(); }
        public void setStorageContents(ItemStack[] contents) { setContents(contents); }
        public boolean isEmpty() {
            refresh();
            for (ItemStack s : items) {
                if (s != null && !s.getType().isAir() && s.getAmount() > 0) {
                    return false;
                }
            }
            return true;
        }
        public org.bukkit.Location getLocation() {
            return location == null ? null : location.clone();
        }
        public int getMaxStackSize() { return 64; }
        int size() { return items.length; }
        String line(int index) {
            if (index < 0 || index >= items.length) {
                return "-";
            }
            String line = StackImpl.line(items[index]);
            return line == null ? "-" : line;
        }
        void setLine(int index, String line) {
            if (index >= 0 && index < items.length) {
                items[index] = line == null || line.equals("-") ? null : StackImpl.parse(line);
            }
        }
        public java.util.ListIterator<ItemStack> iterator() {
            return java.util.Arrays.asList(getContents()).listIterator();
        }
        public java.util.ListIterator<ItemStack> iterator(int index) {
            return java.util.Arrays.asList(getContents()).listIterator(index);
        }
        public void clear() { setContents(null); }
        public void clear(int index) { setItem(index, null); }
        public void clear(int start, int end) {
            for (int i = Math.max(0, start); i < Math.min(items.length, end); i++) {
                put(i, null);
            }
        }

        /**
         * Holder by real block material: ChestSort проверяет
         * {@code holder instanceof Chest} (или Barrel/ShulkerBox).
         */
        private org.bukkit.inventory.InventoryHolder makeHolder() {
            if (location == null || self == null) {
                return null;
            }
            org.bukkit.Material material =
                    org.bukkit.Material.matchMaterial(holderName == null ? "" : holderName);
            if (material == null || material.isAir()) {
                material = switch (type) {
                    case CHEST -> org.bukkit.Material.CHEST;
                    case HOPPER -> org.bukkit.Material.HOPPER;
                    case DISPENSER -> org.bukkit.Material.DISPENSER;
                    case FURNACE -> org.bukkit.Material.FURNACE;
                    case BLAST_FURNACE -> org.bukkit.Material.BLAST_FURNACE;
                    case SMOKER -> org.bukkit.Material.SMOKER;
                    default -> null;
                };
            }
            if (material == null) {
                return null;
            }
            String key = material.getKey().getKey();
            // Настоящее состояние блока: метки плагина (PDC), таблица лута,
            // имя и `update()`. Инвентарь — сам верх окна, чтобы правки в
            // событии не расходились с окном.
            BlockSnapshots.State real = BlockSnapshots.stateOf(location.getBlock());
            if (real instanceof ContainerStateImpl state && !key.equals("ender_chest")) {
                state.top = self;
                Class<?> face = ContainerStateImpl.interfaceFor(state.getType().getKey().getKey());
                // ChestSort проверяет instanceof Chest, а не только Barrel.
                return (org.bukkit.inventory.InventoryHolder) (face == org.bukkit.block.Barrel.class
                        || face == org.bukkit.block.ShulkerBox.class
                        ? Stub.ofAll(new Class<?>[] {face, org.bukkit.block.Chest.class}, state) : state.api());
            }
            HolderImpl impl = new HolderImpl(material, self, location);
            if (key.equals("barrel")) {
                // ChestSort проверяет instanceof Chest, а не только Barrel.
                return (org.bukkit.inventory.InventoryHolder) Stub.ofAll(
                        new Class<?>[] {org.bukkit.block.Barrel.class, org.bukkit.block.Chest.class},
                        impl);
            }
            if (key.endsWith("shulker_box")) {
                return (org.bukkit.inventory.InventoryHolder) Stub.ofAll(
                        new Class<?>[] {org.bukkit.block.ShulkerBox.class,
                                org.bukkit.block.Chest.class},
                        impl);
            }
            if (key.equals("hopper")) {
                return Stub.of(org.bukkit.block.Hopper.class, impl);
            }
            if (key.equals("dispenser")) {
                return Stub.of(org.bukkit.block.Dispenser.class, impl);
            }
            if (key.equals("dropper")) {
                return Stub.of(org.bukkit.block.Dropper.class, impl);
            }
            if (key.equals("furnace")) {
                return Stub.of(org.bukkit.block.Furnace.class, impl);
            }
            if (key.equals("blast_furnace")) {
                return Stub.of(org.bukkit.block.BlastFurnace.class, impl);
            }
            if (key.equals("smoker")) {
                return Stub.of(org.bukkit.block.Smoker.class, impl);
            }
            if (key.equals("ender_chest")) {
                return null;
            }
            if (key.contains("chest") || type == InventoryType.CHEST) {
                return Stub.of(org.bukkit.block.Chest.class, impl);
            }
            return null;
        }
    }

    /** Общие методы block-state holder'а контейнера. */
    static final class HolderImpl {
        private final org.bukkit.Material material;
        private final Inventory inventory;
        private final org.bukkit.Location location;

        HolderImpl(org.bukkit.Material material, Inventory inventory,
                org.bukkit.Location location) {
            this.material = material;
            this.inventory = inventory;
            this.location = location;
        }

        public Inventory getInventory() { return inventory; }
        public org.bukkit.Material getType() { return material; }
        public org.bukkit.World getWorld() { return location.getWorld(); }
        public org.bukkit.Location getLocation() { return location.clone(); }
        public org.bukkit.block.Block getBlock() { return location.getBlock(); }
        public boolean isPlaced() { return true; }
        public void update() {}
        @Override
        public String toString() { return "Chunkwake" + material; }
    }

    private int topSize() { return top.getSize(); }
    private boolean playerMenu() { return type == InventoryType.CRAFTING; }

    public Inventory getTopInventory() { return top; }
    public Inventory getBottomInventory() { return player.api.getInventory(); }
    public HumanEntity getPlayer() { return player.api; }
    public InventoryType getType() { return type; }
    public Component title() { return title; }
    public String getTitle() { return ChunkwakeServer.plain(title); }
    public String getOriginalTitle() { return getTitle(); }
    public void setTitle(String t) {}
    public org.bukkit.inventory.MenuType getMenuType() {
        String key = switch (type) {
            case CRAFTING, CREATIVE -> null;
            case WORKBENCH -> "crafting";
            case ENCHANTING -> "enchantment";
            case BREWING -> "brewing_stand";
            case CARTOGRAPHY -> "cartography_table";
            case DISPENSER, DROPPER -> "generic_3x3";
            case CRAFTER -> "crafter_3x3";
            case CHEST, ENDER_CHEST, BARREL, PLAYER -> "generic_9x" + Math.clamp((topSize() + 8) / 9, 1, 6);
            default -> type.name().toLowerCase(java.util.Locale.ROOT);
        };
        return key == null ? null : org.bukkit.Registry.MENU.get(org.bukkit.NamespacedKey.minecraft(key));
    }
    public boolean setProperty(InventoryView.Property p, int v) { return false; }
    public void open() { player.openInventory(api); }
    public void close() { player.api.closeInventory(); }
    public int countSlots() { return playerMenu() ? 46 : topSize() + 36; }

    /** Предмет из события клика, вне события — то, что игрок держит на курсоре. */
    public ItemStack getCursor() {
        if (clicked == Integer.MIN_VALUE) {
            return player.getItemOnCursor();
        }
        // Пустой курсор у CraftBukkit — воздух, не null.
        return cursor == null ? new StackImpl(org.bukkit.Material.AIR, 0) : cursor;
    }

    public void setCursor(ItemStack s) {
        cursor = s;
        player.setItemOnCursor(s);
    }

    public Inventory getInventory(int raw) {
        if (raw < 0) {
            return null;
        }
        if (playerMenu()) {
            return raw < 5 ? top : getBottomInventory();
        }
        return raw < topSize() ? top : getBottomInventory();
    }

    /** Сырой слот → индекс в своём инвентаре (`CraftInventoryView.convertSlot`). */
    public int convertSlot(int raw) {
        if (playerMenu()) {
            if (raw < 5) {
                return raw;
            }
            if (raw < 9) {
                return 39 - (raw - 5);
            }
            if (raw == 45) {
                return 40;
            }
            return raw >= 36 ? raw - 36 : raw;
        }
        if (raw < topSize()) {
            return raw;
        }
        int b = raw - topSize();
        return b < 27 ? b + 9 : b - 27;
    }

    public SlotType getSlotType(int raw) {
        if (raw < 0) {
            return SlotType.OUTSIDE;
        }
        if (playerMenu()) {
            if (raw == 0) {
                return SlotType.RESULT;
            }
            if (raw < 5) {
                return SlotType.CRAFTING;
            }
            if (raw < 9) {
                return SlotType.ARMOR;
            }
            if (raw == 45) {
                return SlotType.QUICKBAR;
            }
            return raw >= 36 ? SlotType.QUICKBAR : SlotType.CONTAINER;
        }
        if (raw < topSize()) {
            return switch (type) {
                case WORKBENCH -> raw == 0 ? SlotType.RESULT : SlotType.CRAFTING;
                case FURNACE, BLAST_FURNACE, SMOKER -> raw == 2 ? SlotType.RESULT : raw == 1 ? SlotType.FUEL : SlotType.CRAFTING;
                case ENCHANTING -> SlotType.CRAFTING;
                case GRINDSTONE -> raw == 2 ? SlotType.RESULT : SlotType.CRAFTING;
                default -> SlotType.CONTAINER;
            };
        }
        return raw - topSize() >= 27 ? SlotType.QUICKBAR : SlotType.CONTAINER;
    }

    public ItemStack getItem(int raw) {
        if (raw == clicked) {
            return current;
        }
        Inventory inv = getInventory(raw);
        return inv == null ? null : inv.getItem(convertSlot(raw));
    }

    public void setItem(int raw, ItemStack s) {
        Inventory inv = getInventory(raw);
        if (inv != null) {
            inv.setItem(convertSlot(raw), s);
            if (raw == clicked) {
                current = inv.getItem(convertSlot(raw));
            }
        }
    }
}
