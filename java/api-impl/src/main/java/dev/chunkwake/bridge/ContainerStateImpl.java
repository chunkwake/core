package dev.chunkwake.bridge;

import org.bukkit.block.Block;
import org.bukkit.block.BlockState;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.BrewerInventory;
import org.bukkit.inventory.FurnaceInventory;
import org.bukkit.inventory.Inventory;

/**
 * Block state контейнера: {@code Chest}, {@code Barrel}, {@code Furnace} и т. п.
 * {@code getInventory()} читает живой block entity; {@code update()} не нужен,
 * потому что записи применяются сразу.
 */
final class ContainerStateImpl extends BlockSnapshots.Tile implements LootAndSpawnerFacets.NeverRefilled {
    /** Лениво: {@code InventoryType} тянет реестры, а снимку он нужен только для инвентаря. */
    private InventoryType type;
    private ContainerInventory inventory;

    ContainerStateImpl(String key) {
        super(interfaceFor(key));
    }

    @Override
    BlockSnapshots.State blank() {
        return new ContainerStateImpl(getType().getKey().getKey());
    }

    /** Инвентарь и таймеры пишутся сразу: снимок их не перетирает. */
    @Override
    java.util.Set<String> liveKeys() {
        return java.util.Set.of("Items", "cooking_time_spent", "cooking_total_time", "lit_time_remaining",
                "lit_total_time", "speed_multiplier", "RecipesUsed", "Paper.CookSpeedMultiplier", "BrewTime",
                "total_brew_time", "Fuel", "total_fuel", "crafting_ticks_remaining", "disabled_slots",
                "triggered", "last_interacted_slot", "TransferCooldown");
    }

    /** Интерфейс по имени блока; {@code null} — не контейнер. */
    static Class<? extends BlockState> interfaceFor(String key) {
        if (key.endsWith("shulker_box")) {
            return org.bukkit.block.ShulkerBox.class;
        }
        if (key.endsWith("copper_chest")) {
            return org.bukkit.block.Chest.class;
        }
        return switch (key) {
            case "barrel" -> org.bukkit.block.Barrel.class;
            case "furnace" -> org.bukkit.block.Furnace.class;
            case "blast_furnace" -> org.bukkit.block.BlastFurnace.class;
            case "smoker" -> org.bukkit.block.Smoker.class;
            case "hopper" -> org.bukkit.block.Hopper.class;
            case "dispenser" -> org.bukkit.block.Dispenser.class;
            case "dropper" -> org.bukkit.block.Dropper.class;
            case "brewing_stand" -> org.bukkit.block.BrewingStand.class;
            case "crafter" -> org.bukkit.block.Crafter.class;
            case "chiseled_bookshelf" -> org.bukkit.block.ChiseledBookshelf.class;
            case "ender_chest" -> org.bukkit.block.EnderChest.class;
            case "chest", "trapped_chest" -> org.bukkit.block.Chest.class;
            default -> null;
        };
    }

    private static InventoryType typeFor(String key) {
        return switch (key) {
            case "barrel" -> InventoryType.BARREL;
            case "furnace" -> InventoryType.FURNACE;
            case "blast_furnace" -> InventoryType.BLAST_FURNACE;
            case "smoker" -> InventoryType.SMOKER;
            case "hopper" -> InventoryType.HOPPER;
            case "dispenser" -> InventoryType.DISPENSER;
            case "dropper" -> InventoryType.DROPPER;
            case "brewing_stand" -> InventoryType.BREWING;
            case "crafter" -> InventoryType.CRAFTER;
            case "chiseled_bookshelf" -> InventoryType.CHISELED_BOOKSHELF;
            default -> key.endsWith("shulker_box")
                    ? InventoryType.SHULKER_BOX : InventoryType.CHEST;
        };
    }

    private static Class<?> inventoryInterface(InventoryType type) {
        return switch (type) {
            case FURNACE, BLAST_FURNACE, SMOKER -> FurnaceInventory.class;
            case BREWING -> BrewerInventory.class;
            case CHISELED_BOOKSHELF -> org.bukkit.inventory.ChiseledBookshelfInventory.class;
            default -> Inventory.class;
        };
    }

    /** Инвентарь снимка вне мира ({@code BlockStateMeta}, {@code createBlockState}). */
    private SnapshotInventory loose;

    private SnapshotInventory loose() {
        if (loose == null) {
            type = typeFor(getType().getKey().getKey());
            loose = new SnapshotInventory(this, type, inventoryInterface(type));
        }
        return loose;
    }

    @Override
    java.util.Map<String, Object> collected() {
        if (loose != null) {
            java.util.List<Object> items = loose.items();
            put("Items", items.isEmpty() ? null : items);
        }
        return nbt();
    }

    private ContainerInventory inventory() {
        if (inventory == null) {
            type = typeFor(getType().getKey().getKey());
            inventory = new ContainerInventory(block, this, type,
                    inventoryInterface(type));
        }
        return inventory;
    }

    /** Верх открытого окна, если состояние — его владелец. */
    Inventory top;

    public Inventory getInventory() { return top != null ? top : block == null ? loose().api : inventory().api; }
    public Inventory getSnapshotInventory() { return getInventory(); }
    public Inventory getBlockInventory() { return getInventory(); }
    public java.util.List<org.bukkit.entity.HumanEntity> getViewers() { return getInventory().getViewers(); }

    /** Имя поля моста → ключ NBT блок-сущности. */
    private static String nbtKey(String key) {
        return switch (key) {
            case "burn" -> "lit_time_remaining";
            case "cook" -> "cooking_time_spent";
            case "cook_total" -> "cooking_total_time";
            case "speed" -> "Paper.CookSpeedMultiplier";
            case "brew_time" -> "BrewTime";
            case "brew_total" -> "total_brew_time";
            case "fuel" -> "Fuel";
            case "crafting_ticks" -> "crafting_ticks_remaining";
            case "triggered" -> "triggered";
            case "last_slot" -> "last_interacted_slot";
            default -> null;
        };
    }

    /** Печь/варилка/крафтер: поля `Container.getState()`. */
    private String pos() {
        return block.getX() + " " + block.getY() + " " + block.getZ();
    }

    private java.util.Map<String, String> state() {
        if (block == null) {
            java.util.Map<String, String> out = new java.util.HashMap<>();
            for (String key : java.util.List.of("burn", "cook", "cook_total", "speed", "brew_time", "brew_total",
                    "fuel", "crafting_ticks", "triggered", "last_slot")) {
                if (nbt().get(nbtKey(key)) instanceof Number n) {
                    out.put(key, n.toString());
                }
            }
            int disabled = 0;
            if (nbt().get("disabled_slots") instanceof int[] slots) {
                for (int slot : slots) {
                    disabled |= 1 << slot;
                }
            }
            out.put("disabled", Integer.toString(disabled));
            return out;
        }
        String data = WorldImpl.request(block.getWorld(), "container state " + pos());
        java.util.Map<String, String> out = new java.util.HashMap<>();
        for (String line : data.split("\n", -1)) {
            int space = line.indexOf(' ');
            if (space > 0) {
                out.put(line.substring(0, space), line.substring(space + 1).trim());
            }
        }
        return out;
    }

    private int stateInt(String key, int fallback) {
        try {
            return Integer.parseInt(state().getOrDefault(key, Integer.toString(fallback)));
        } catch (NumberFormatException e) {
            return fallback;
        }
    }

    private double stateDouble(String key, double fallback) {
        try {
            return Double.parseDouble(state().getOrDefault(key, Double.toString(fallback)));
        } catch (NumberFormatException e) {
            return fallback;
        }
    }

    private void setState(String key, String value) {
        if (block == null) {
            if (key.equals("slot")) {
                int slot = value.charAt(0) - '0';
                java.util.TreeSet<Integer> all = new java.util.TreeSet<>();
                for (int i = 0; i < 9; i++) {
                    if (i == slot ? value.endsWith("1") : isSlotDisabled(i)) {
                        all.add(i);
                    }
                }
                put("disabled_slots", all.stream().mapToInt(Integer::intValue).toArray());
            } else if (nbtKey(key) != null) {
                Double number = Double.valueOf(value);
                put(nbtKey(key), key.equals("speed") ? (Object) number : (Object) number.intValue());
            }
            return;
        }
        WorldImpl.request(block.getWorld(), "container setstate " + pos() + " " + key + " " + value);
    }

    // --- Furnace ---

    public short getBurnTime() { return (short) stateInt("burn", 0); }
    public void setBurnTime(short value) { setState("burn", Short.toString(value)); }
    public short getCookTime() { return (short) stateInt("cook", 0); }
    public void setCookTime(short value) { setState("cook", Short.toString(value)); }
    public int getCookTimeTotal() { return stateInt("cook_total", 0); }
    public void setCookTimeTotal(int value) { setState("cook_total", Integer.toString(value)); }
    public double getCookSpeedMultiplier() { return stateDouble("speed", 1.0); }
    public void setCookSpeedMultiplier(double value) {
        setState("speed", Double.toString(value));
    }
    public java.util.Map<org.bukkit.inventory.CookingRecipe<?>, Integer> getRecipesUsed() {
        java.util.Map<org.bukkit.inventory.CookingRecipe<?>, Integer> out =
                new java.util.LinkedHashMap<>();
        if (block == null) {
            return out;
        }
        for (String line : WorldImpl.request(block.getWorld(), "container state " + pos())
                .split("\n", -1)) {
            String[] p = line.trim().split(" ", -1);
            if (p.length != 9 || !p[0].equals("recipe")) {
                continue;
            }
            int count;
            int kind;
            int resultCount;
            int time;
            float experience;
            try {
                count = Integer.parseInt(p[2]);
                kind = Integer.parseInt(p[3]);
                resultCount = Integer.parseInt(p[6]);
                time = Integer.parseInt(p[7]);
                experience = Float.parseFloat(p[8]);
            } catch (NumberFormatException e) {
                continue;
            }
            org.bukkit.NamespacedKey key = org.bukkit.NamespacedKey.fromString(p[1]);
            org.bukkit.Material input = org.bukkit.Material.matchMaterial(p[4]);
            org.bukkit.Material result = org.bukkit.Material.matchMaterial(p[5]);
            if (key == null || input == null || result == null || result.isAir()) {
                continue;
            }
            org.bukkit.inventory.ItemStack item =
                    new org.bukkit.inventory.ItemStack(result, Math.max(1, resultCount));
            org.bukkit.inventory.CookingRecipe<?> recipe = switch (kind) {
                case 1 -> new org.bukkit.inventory.BlastingRecipe(
                        key, item, input, experience, time);
                case 2 -> new org.bukkit.inventory.SmokingRecipe(
                        key, item, input, experience, time);
                default -> new org.bukkit.inventory.FurnaceRecipe(
                        key, item, input, experience, time);
            };
            out.put(recipe, count);
        }
        return out;
    }

    public int getRecipeUsedCount(org.bukkit.NamespacedKey key) {
        if (key == null || block == null) {
            return 0;
        }
        for (String line : WorldImpl.request(block.getWorld(), "container state " + pos())
                .split("\n", -1)) {
            String[] parts = line.trim().split(" ", -1);
            if (parts.length >= 3 && parts[0].equals("recipe")
                    && parts[1].equals(key.toString())) {
                try {
                    return Integer.parseInt(parts[2]);
                } catch (NumberFormatException e) {
                    return 0;
                }
            }
        }
        return 0;
    }

    public boolean hasRecipeUsedCount(org.bukkit.NamespacedKey key) {
        return getRecipeUsedCount(key) > 0;
    }

    public void setRecipeUsedCount(org.bukkit.inventory.CookingRecipe<?> recipe, int count) {
        if (recipe != null) {
            setState("recipe", recipe.getKey() + " " + Math.max(0, count));
        }
    }

    public void setRecipesUsed(
            java.util.Map<org.bukkit.inventory.CookingRecipe<?>, Integer> recipes) {
        setState("recipes_clear", "1");
        if (recipes != null) {
            for (var entry : recipes.entrySet()) {
                setRecipeUsedCount(entry.getKey(), entry.getValue() == null ? 0 : entry.getValue());
            }
        }
    }

    // --- BrewingStand ---

    public int getBrewingTime() { return stateInt("brew_time", 0); }
    public void setBrewingTime(int value) { setState("brew_time", Integer.toString(value)); }
    public int getRecipeBrewTime() { return stateInt("brew_total", 400); }
    public void setRecipeBrewTime(int value) {
        if (value <= 0) {
            throw new IllegalArgumentException("recipeBrewTime must be positive");
        }
        setState("brew_total", Integer.toString(value));
    }
    public int getFuelLevel() { return stateInt("fuel", 0); }
    public void setFuelLevel(int value) { setState("fuel", Integer.toString(value)); }

    // --- Crafter ---

    public int getCraftingTicks() { return stateInt("crafting_ticks", 0); }
    public void setCraftingTicks(int value) {
        setState("crafting_ticks", Integer.toString(Math.max(0, value)));
    }
    public boolean isSlotDisabled(int slot) {
        if (slot < 0 || slot > 8) {
            throw new IllegalArgumentException("slot must be 0..8");
        }
        return (stateInt("disabled", 0) & (1 << slot)) != 0;
    }
    public void setSlotDisabled(int slot, boolean disabled) {
        if (slot < 0 || slot > 8) {
            throw new IllegalArgumentException("slot must be 0..8");
        }
        setState("slot", slot + " " + (disabled ? "1" : "0"));
    }
    public boolean isTriggered() { return stateInt("triggered", 0) != 0; }
    public void setTriggered(boolean value) { setState("triggered", value ? "1" : "0"); }

    // --- ChiseledBookshelf ---

    public int getLastInteractedSlot() { return stateInt("last_slot", -1); }
    public void setLastInteractedSlot(int value) {
        setState("last_slot", Integer.toString(value));
    }
    public int getSlot(org.bukkit.util.Vector vector) {
        if (vector == null
                || !(block.getBlockData() instanceof org.bukkit.block.data.Directional shelf)) {
            return -1;
        }
        String facing = shelf.getFacing().name().toLowerCase(java.util.Locale.ROOT);
        String line = WorldImpl.request(block.getWorld(),
                "container shelfslot " + pos() + " " + facing + " " + facing + " "
                        + vector.getX() + " " + vector.getY() + " " + vector.getZ());
        try {
            return Integer.parseInt(line.trim());
        } catch (NumberFormatException e) {
            return -1;
        }
    }

    // --- Dispenser, Dropper, Hopper, ShulkerBox ---

    /** {@code Dispenser.dispense}: один предмет по правилам раздатчика. */
    public boolean dispense() {
        return block != null && BlockStatesMore.ask(this, "dispense", "").equals("1");
    }

    public void drop() { dispense(); }

    public int getTransferCooldown() {
        if (block == null) {
            return 0;
        }
        return Integer.parseInt("0" + BlockStatesMore.ask(this, "hopper", ""));
    }

    public void setTransferCooldown(int ticks) {
        com.google.common.base.Preconditions.checkArgument(ticks >= 0, "Cooldown cannot be negative: %s", ticks);
        if (block != null) {
            BlockStatesMore.ask(this, "hopper", Integer.toString(ticks));
        }
    }

    /** Цвет шалкера по блоку; у некрашеного — {@code null}. */
    public org.bukkit.DyeColor getColor() {
        String key = getType().getKey().getKey();
        return key.equals("shulker_box") ? null : org.bukkit.DyeColor.valueOf(
                key.replace("_shulker_box", "").toUpperCase(java.util.Locale.ROOT));
    }

    // --- EnderChest ---

    public boolean isOpen() { return stateInt("open", 0) != 0; }
    public void open() { setState("open", "1"); }
    public void close() { setState("open", "0"); }
    public boolean isBlocked() { return stateInt("blocked", 0) != 0; }
}
