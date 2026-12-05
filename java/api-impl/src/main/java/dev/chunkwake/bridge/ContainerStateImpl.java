package dev.chunkwake.bridge;

import org.bukkit.Material;
import org.bukkit.World;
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
final class ContainerStateImpl {
    final BlockState api;
    private final Block block;
    private final Material material;
    private final InventoryType type;
    private ContainerInventory inventory;

    private ContainerStateImpl(Block block, Material material, Class<?> iface,
            InventoryType type) {
        this.block = block;
        this.material = material;
        this.type = type;
        this.api = proxy(iface, this);
    }

    @SuppressWarnings({"rawtypes", "unchecked"})
    private static BlockState proxy(Class iface, Object impl) {
        return (BlockState) Stub.of((Class) iface, impl);
    }

    /** {@code null}, если блок не контейнер. */
    static BlockState of(Block block) {
        Material material = block.getType();
        Class<?> iface = interfaceFor(material);
        if (iface == null) {
            return null;
        }
        return new ContainerStateImpl(block, material, iface, typeFor(material)).api;
    }

    static boolean supports(Material material) {
        return interfaceFor(material) != null;
    }

    private static Class<?> interfaceFor(Material material) {
        String key = material.getKey().getKey();
        if (key.equals("barrel")) {
            return org.bukkit.block.Barrel.class;
        }
        if (key.endsWith("shulker_box")) {
            return org.bukkit.block.ShulkerBox.class;
        }
        if (key.equals("furnace")) {
            return org.bukkit.block.Furnace.class;
        }
        if (key.equals("blast_furnace")) {
            return org.bukkit.block.BlastFurnace.class;
        }
        if (key.equals("smoker")) {
            return org.bukkit.block.Smoker.class;
        }
        if (key.equals("hopper")) {
            return org.bukkit.block.Hopper.class;
        }
        if (key.equals("dispenser")) {
            return org.bukkit.block.Dispenser.class;
        }
        if (key.equals("dropper")) {
            return org.bukkit.block.Dropper.class;
        }
        if (key.equals("brewing_stand")) {
            return org.bukkit.block.BrewingStand.class;
        }
        if (key.equals("crafter")) {
            return org.bukkit.block.Crafter.class;
        }
        if (key.equals("chiseled_bookshelf")) {
            return org.bukkit.block.ChiseledBookshelf.class;
        }
        if (key.equals("ender_chest")) {
            return org.bukkit.block.EnderChest.class;
        }
        if (key.equals("chest") || key.equals("trapped_chest")
                || key.endsWith("copper_chest")) {
            return org.bukkit.block.Chest.class;
        }
        return null;
    }

    private static InventoryType typeFor(Material material) {
        String key = material.getKey().getKey();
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

    private ContainerInventory inventory() {
        if (inventory == null) {
            inventory = new ContainerInventory(block, this, type,
                    inventoryInterface(type));
        }
        return inventory;
    }

    public Inventory getInventory() { return inventory().api; }
    public Inventory getSnapshotInventory() { return inventory().api; }
    public Inventory getBlockInventory() { return inventory().api; }
    public java.util.List<org.bukkit.entity.HumanEntity> getViewers() {
        return inventory().getViewers();
    }

    public Block getBlock() { return block; }
    public Material getType() { return material; }
    public World getWorld() { return block.getWorld(); }
    public org.bukkit.Location getLocation() { return block.getLocation(); }
    public int getX() { return block.getX(); }
    public int getY() { return block.getY(); }
    public int getZ() { return block.getZ(); }
    public org.bukkit.Chunk getChunk() { return block.getChunk(); }
    public org.bukkit.block.data.BlockData getBlockData() { return block.getBlockData(); }
    public byte getLightLevel() { return block.getLightLevel(); }
    public boolean isPlaced() { return block.getType() == material; }
    public boolean update() { return isPlaced(); }
    public boolean update(boolean applyPhysics) { return update(); }
    public boolean update(boolean applyPhysics, boolean allowSnapshot) { return update(); }
    public BlockState getSnapshot() { return api; }
    public BlockState copy() { return api; }

    public void setType(Material type) { block.setType(type); }
    public void setBlockData(org.bukkit.block.data.BlockData data) { block.setBlockData(data); }

    /** Печь/варилка/крафтер: поля `Container.getState()`. */
    private String pos() {
        return block.getX() + " " + block.getY() + " " + block.getZ();
    }

    private java.util.Map<String, String> state() {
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
        if (key == null) {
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
                || !(block.getBlockData() instanceof org.bukkit.block.data.Directional data)) {
            return -1;
        }
        String facing = data.getFacing().name().toLowerCase(java.util.Locale.ROOT);
        String line = WorldImpl.request(block.getWorld(),
                "container shelfslot " + pos() + " " + facing + " " + facing + " "
                        + vector.getX() + " " + vector.getY() + " " + vector.getZ());
        try {
            return Integer.parseInt(line.trim());
        } catch (NumberFormatException e) {
            return -1;
        }
    }

    // --- EnderChest ---

    public boolean isOpen() { return stateInt("open", 0) != 0; }
    public void open() { setState("open", "1"); }
    public void close() { setState("open", "0"); }
    public boolean isBlocked() { return stateInt("blocked", 0) != 0; }
}
