package dev.chunkwake.bridge;

import org.bukkit.Material;
import org.bukkit.inventory.ItemFactory;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.ItemMeta;

/**
 * {@link ItemFactory} в объёме CraftItemFactory: мета по типу, сравнение (нет
 * меты — то же, что пустая), перенос на другой тип. Наложение чар «как со
 * стола» — мягкие заглушки.
 */
final class ItemFactoryImpl {
    static final ItemFactory API = Stub.of(ItemFactory.class, new ItemFactoryImpl());

    private ItemFactoryImpl() {}

    private static ItemMetaImpl own(ItemMeta meta) {
        if (meta instanceof ItemMetaImpl m) {
            m.flush();
            return m;
        }
        throw new IllegalArgumentException("Meta of " + (meta == null ? null : meta.getClass())
                + " not created by CraftItemFactory");
    }

    public ItemMeta getItemMeta(Material type) {
        com.google.common.base.Preconditions.checkArgument(type != null, "Material cannot be null");
        return ItemKinds.create(type, new StackImpl.Data());
    }

    /** {@code ItemFactory#getDefaultLeatherColor}: ванильный цвет кожи. */
    public org.bukkit.Color getDefaultLeatherColor() {
        return org.bukkit.Color.fromRGB(0xA06540);
    }

    /** {@code ItemFactory#createItemStack(String)}: разбор как у {@code /give}. */
    public ItemStack createItemStack(String input) {
        if (input == null || input.isBlank()) {
            throw new IllegalArgumentException("input cannot be empty");
        }
        ItemStack stack = StackImpl.parse(Bridge.world("itemstack " + input.trim()));
        if (stack.getType() == Material.AIR) {
            throw new IllegalArgumentException("Unknown item: " + input);
        }
        return stack;
    }

    public boolean equals(ItemMeta a, ItemMeta b) {
        if (a == b) {
            return true;
        }
        StackImpl.Data left = a == null ? new StackImpl.Data() : own(a).data;
        StackImpl.Data right = b == null ? new StackImpl.Data() : own(b).data;
        return left.equals(right);
    }

    public ItemMeta asMetaFor(ItemMeta meta, Material type) {
        com.google.common.base.Preconditions.checkArgument(type != null, "Material cannot be null");
        return ItemKinds.create(type, own(meta).data.copy());
    }

    public ItemMeta asMetaFor(ItemMeta meta, ItemStack stack) {
        com.google.common.base.Preconditions.checkArgument(stack != null, "ItemStack stack cannot be null");
        return asMetaFor(meta, stack.getType());
    }

    /** Обычная мета годится любому предмету, особая — только предметам своего вида. */
    public boolean isApplicable(ItemMeta meta, Material type) {
        if (type == null || meta == null) {
            return false;
        }
        ItemMetaImpl mine = own(meta);
        ItemMetaImpl target = ItemKinds.create(type, new StackImpl.Data());
        return target != null && (mine.getClass() == ItemMetaImpl.class || mine.getClass().isInstance(target));
    }

    public boolean isApplicable(ItemMeta meta, ItemStack stack) {
        return stack != null && isApplicable(meta, stack.getType());
    }

    public Material getSpawnEgg(org.bukkit.entity.EntityType type) {
        return type == null ? null : Material.matchMaterial(type.getKey().getKey() + "_spawn_egg");
    }

    public net.kyori.adventure.text.Component displayName(ItemStack stack) {
        net.kyori.adventure.text.Component name = stack.effectiveName();
        return name;
    }

    public String getI18NDisplayName(ItemStack stack) {
        return stack == null ? null : net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer
                .legacySection().serialize(stack.effectiveName());
    }

    public ItemStack ensureServerConversions(ItemStack stack) {
        return ItemBridge.asCraftStack(stack).clone();
    }

    public net.md_5.bungee.api.chat.hover.content.Content hoverContentOf(ItemStack stack) {
        return new net.md_5.bungee.api.chat.hover.content.Item(stack.getType().getKey().toString(),
                stack.getAmount(), null);
    }

    public net.md_5.bungee.api.chat.hover.content.Content hoverContentOf(org.bukkit.entity.Entity entity) {
        return hoverContentOf(entity, entity.customName() == null ? null : entity.getCustomName());
    }

    public net.md_5.bungee.api.chat.hover.content.Content hoverContentOf(org.bukkit.entity.Entity entity,
            String customName) {
        return hoverContentOf(entity, customName == null ? null
                : new net.md_5.bungee.api.chat.TextComponent(customName));
    }

    public net.md_5.bungee.api.chat.hover.content.Content hoverContentOf(org.bukkit.entity.Entity entity,
            net.md_5.bungee.api.chat.BaseComponent customName) {
        return new net.md_5.bungee.api.chat.hover.content.Entity(entity.getType().getKey().toString(),
                entity.getUniqueId().toString(), customName);
    }

    public net.md_5.bungee.api.chat.hover.content.Content hoverContentOf(org.bukkit.entity.Entity entity,
            net.md_5.bungee.api.chat.BaseComponent[] customName) {
        return hoverContentOf(entity, customName == null ? null
                : new net.md_5.bungee.api.chat.TextComponent(customName));
    }

    public net.kyori.adventure.text.event.HoverEvent<net.kyori.adventure.text.event.HoverEvent.ShowItem> asHoverEvent(
            ItemStack stack, java.util.function.UnaryOperator<net.kyori.adventure.text.event.HoverEvent.ShowItem> op) {
        return net.kyori.adventure.text.event.HoverEvent.showItem(op.apply(
                net.kyori.adventure.text.event.HoverEvent.ShowItem.showItem(stack.getType().getKey(), stack.getAmount())));
    }

    public ItemStack enchantWithLevels(ItemStack stack, int levels, boolean treasure, java.util.Random random) {
        if (levels < 1 || levels > 30) {
            throw new IllegalArgumentException("levels must be in range [1, 30]");
        }
        return enchant(stack, levels, treasure);
    }

    /** То же, но только из переданного набора чар. */
    public ItemStack enchantWithLevels(ItemStack stack, int levels,
            io.papermc.paper.registry.set.RegistryKeySet<org.bukkit.enchantments.Enchantment> keys,
            java.util.Random random) {
        if (levels < 1 || levels > 30) {
            throw new IllegalArgumentException("levels must be in range [1, 30]");
        }
        java.util.Objects.requireNonNull(keys, "keySet");
        String names = keys.values().stream().map(k -> k.key().asString())
                .collect(java.util.stream.Collectors.joining(","));
        return enchant(stack, levels, "=" + names);
    }

    public ItemStack enchantItem(org.bukkit.entity.Entity entity, ItemStack stack, int level, boolean treasure) {
        return enchant(stack, level, treasure);
    }

    public ItemStack enchantItem(org.bukkit.World world, ItemStack stack, int level, boolean treasure) {
        return enchant(stack, level, treasure);
    }

    public ItemStack enchantItem(ItemStack stack, int level, boolean treasure) {
        return enchant(stack, level, treasure);
    }

    /** {@code EnchantmentHelper.enchantItem}: книга становится зачарованной. */
    private static ItemStack enchant(ItemStack stack, int levels, boolean treasure) {
        return enchant(stack, levels, treasure ? "1" : "0");
    }

    /** `source`: 0 — стол, 1 — с сокровищами, `=ключи` — только они. */
    private static ItemStack enchant(ItemStack stack, int levels, String source) {
        if (stack == null || stack.isEmpty()) {
            throw new IllegalArgumentException("ItemStack must not be empty");
        }
        boolean book = stack.getType() == Material.BOOK;
        ItemStack out = book ? new ItemStack(Material.ENCHANTED_BOOK) : stack.clone();
        String picked = Bridge.world("srv enchant " + stack.getType().getKey() + " " + levels
                + " " + source).trim();
        if (picked.isEmpty()) {
            return stack.clone();
        }
        ItemMeta meta = out.getItemMeta();
        for (String line : picked.split("\n")) {
            String[] f = line.split(" ");
            var key = org.bukkit.NamespacedKey.fromString(f[0]);
            var enchantment = org.bukkit.Registry.ENCHANTMENT.get(key);
            if (enchantment == null) {
                continue;
            }
            if (meta instanceof org.bukkit.inventory.meta.EnchantmentStorageMeta stored) {
                stored.addStoredEnchant(enchantment, Integer.parseInt(f[1]), true);
            } else {
                meta.addEnchant(enchantment, Integer.parseInt(f[1]), true);
            }
        }
        out.setItemMeta(meta);
        return out;
    }
}
