package dev.chunkwake.bridge;

import io.papermc.paper.datacomponent.DataComponentType;
import io.papermc.paper.datacomponent.DataComponentTypes;
import io.papermc.paper.datacomponent.item.CustomModelData;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Set;
import net.kyori.adventure.key.Key;
import net.kyori.adventure.text.Component;
import net.minecraft.nbt.ByteTag;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.FloatTag;
import net.minecraft.nbt.IntTag;
import net.minecraft.nbt.ListTag;
import net.minecraft.nbt.StringTag;
import net.minecraft.nbt.Tag;
import org.bukkit.Color;
import org.bukkit.NamespacedKey;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.inventory.ItemRarity;
import org.bukkit.inventory.ItemStack;

/**
 * Paper data components стопки. Действующий набор — компоненты предмета по
 * умолчанию, поверх них патч стопки; значения переводятся через тот же NBT,
 * что сериализация ({@link ComponentCodec} — сложные типы). Тип без перевода
 * значения читается как {@code null}, а запись бросает — тихо потерять
 * компонент хуже.
 */
final class ItemData {
    private ItemData() {
    }

    private static String key(DataComponentType type) {
        return type.getKey().toString();
    }

    static CompoundTag defaults(org.bukkit.Material type) {
        return (CompoundTag) ItemNbtCodec.jsonToTag(ItemDefaults.of(type));
    }

    /** Действующие компоненты: умолчания и патч. */
    private static CompoundTag effective(StackImpl stack) {
        CompoundTag out = stack.isEmpty() ? new CompoundTag() : defaults(stack.getType());
        CompoundTag patch = ItemWire.write(StackImpl.data(stack));
        for (String key : patch.keySet()) {
            if (key.startsWith("!")) {
                out.remove(key.substring(1));
            } else {
                out.put(key, patch.get(key));
            }
        }
        return out;
    }

    static Set<DataComponentType> types(CompoundTag components) {
        Set<DataComponentType> out = new LinkedHashSet<>();
        for (String key : components.keySet()) {
            DataComponentType type = org.bukkit.Registry.DATA_COMPONENT_TYPE.get(NamespacedKey.fromString(key));
            if (type != null) {
                out.add(type);
            }
        }
        return out;
    }

    static Set<DataComponentType> types(StackImpl stack) {
        return types(effective(stack));
    }

    static boolean has(StackImpl stack, DataComponentType type) {
        return effective(stack).get(key(type)) != null;
    }

    static boolean overridden(StackImpl stack, DataComponentType type) {
        CompoundTag patch = ItemWire.write(StackImpl.data(stack));
        return patch.get(key(type)) != null || patch.get("!" + key(type)) != null;
    }

    /** Заменяет патч стопки: {@code value == null} — удалить компонент. */
    private static void patch(StackImpl stack, String key, Tag value, boolean reset) {
        CompoundTag patch = ItemWire.write(StackImpl.data(stack));
        patch.remove(key);
        patch.remove("!" + key);
        if (!reset) {
            if (value != null) {
                patch.put(key, value);
            } else if (defaults(stack.getType()).get(key) != null) {
                patch.put("!" + key, new CompoundTag());
            }
        }
        StackImpl.Data data = new StackImpl.Data();
        ItemWire.read(patch, data);
        stack.replaceData(data);
    }

    private static StackImpl impl(ItemStack stack) {
        return stack instanceof StackImpl s ? s
                : new StackImpl(stack.getType(), stack.getAmount(), StackImpl.data(stack));
    }

    /**
     * {@code CraftItemStack.copyDataFrom}: действующие компоненты источника,
     * прошедшие фильтр; удалённые у источника удаляются и здесь.
     */
    static void copyFrom(StackImpl to, ItemStack source, java.util.function.Predicate<DataComponentType> filter) {
        com.google.common.base.Preconditions.checkArgument(source != null, "source cannot be null");
        com.google.common.base.Preconditions.checkArgument(filter != null, "filter cannot be null");
        if (to.isEmpty() || source.isEmpty()) {
            return;
        }
        CompoundTag own = defaults(to.getType());
        CompoundTag patch = ItemWire.write(StackImpl.data(to));
        CompoundTag from = effective(impl(source));
        for (DataComponentType type : types(from)) {
            if (filter.test(type)) {
                String key = key(type);
                patch.remove("!" + key);
                patch.remove(key);
                if (!from.get(key).equals(own.get(key))) {
                    patch.put(key, from.get(key));
                }
            }
        }
        for (DataComponentType type : types(defaults(source.getType()))) {
            String key = key(type);
            if (from.get(key) == null && filter.test(type)) {
                patch.remove(key);
                if (own.get(key) != null) {
                    patch.put("!" + key, new CompoundTag());
                }
            }
        }
        StackImpl.Data data = new StackImpl.Data();
        ItemWire.read(patch, data);
        to.replaceData(data);
    }

    /** {@code CraftItemStack.matchesWithoutData}: патчи равны без названных типов. */
    static boolean matchesWithout(StackImpl a, ItemStack b, Set<DataComponentType> exclude, boolean ignoreCount) {
        if (a.isEmpty() || b.isEmpty()) {
            return a.isEmpty() && b.isEmpty();
        }
        if (!ignoreCount && a.getAmount() != b.getAmount() || a.getType() != b.getType()) {
            return false;
        }
        CompoundTag left = ItemWire.write(StackImpl.data(a));
        CompoundTag right = ItemWire.write(StackImpl.data(b));
        for (DataComponentType type : exclude) {
            for (String key : List.of(key(type), "!" + key(type))) {
                left.remove(key);
                right.remove(key);
            }
        }
        return left.equals(right);
    }

    /** {@code Item.getDescriptionId}: у блоков — {@code block.*}. */
    static String descriptionId(org.bukkit.Material type) {
        com.google.gson.JsonElement name = ItemDefaults.of(type).get("minecraft:item_name");
        return name != null && name.isJsonObject() && name.getAsJsonObject().has("translate")
                ? name.getAsJsonObject().get("translate").getAsString()
                : "item." + type.getKey().getNamespace() + "." + type.getKey().getKey();
    }

    /** {@code ItemStack.getStyledHoverName}: имя в цвете редкости, своё — курсивом. */
    static Component styledName(StackImpl stack) {
        if (stack.isEmpty()) {
            return Component.empty();
        }
        StackImpl.Data data = StackImpl.data(stack);
        CompoundTag all = effective(stack);
        Component name = data.name;
        if (name == null && data.book != null && data.book.title != null && !data.book.title.isBlank()) {
            name = Component.text(data.book.title);
        }
        if (name == null) {
            Tag item = all.get("minecraft:item_name");
            name = item == null ? Component.translatable(descriptionId(stack.getType()))
                    : ItemNbtCodec.tagToComponent(item);
        }
        Component out = Component.empty().append(name).color(rarity(all, !data.enchants.isEmpty()).color());
        return data.name == null ? out : out.decorate(net.kyori.adventure.text.format.TextDecoration.ITALIC);
    }

    /** {@code ItemStack.getRarity}: чары поднимают редкость. */
    private static ItemRarity rarity(CompoundTag all, boolean enchanted) {
        String own = all.get("minecraft:rarity") instanceof StringTag s ? s.getAsString() : "common";
        ItemRarity base = ItemRarity.valueOf(own.toUpperCase(java.util.Locale.ROOT));
        if (!enchanted) {
            return base;
        }
        return switch (base) {
            case COMMON, UNCOMMON -> ItemRarity.RARE;
            case RARE -> ItemRarity.EPIC;
            default -> base;
        };
    }

    /** {@code ItemStack.isValidRepairItem}: компонент {@code repairable}. */
    static boolean repairableBy(StackImpl stack, ItemStack material) {
        var repairable = get(stack, DataComponentTypes.REPAIRABLE);
        return repairable != null && material != null && !material.isEmpty()
                && repairable.types().contains(io.papermc.paper.registry.TypedKey.create(
                        io.papermc.paper.registry.RegistryKey.ITEM, material.getType().getKey()));
    }

    /** {@code Item.getUseDuration} и его переопределения. */
    static int useDuration(StackImpl stack) {
        if (stack.isEmpty()) {
            return 0;
        }
        String id = stack.getType().getKey().getKey();
        switch (id) {
            case "bow", "crossbow", "trident": return 72000;
            case "spyglass": return 1200;
            case "brush": return 200;
            case "ender_eye": return 0;
            default: break;
        }
        if (id.equals("bundle") || id.endsWith("_bundle")) {
            return 200;
        }
        CompoundTag all = effective(stack);
        if (id.equals("goat_horn")) {
            return all.get("minecraft:instrument") == null ? 0 : 140;
        }
        if (all.get("minecraft:consumable") instanceof CompoundTag c) {
            Tag seconds = c.get("consume_seconds");
            return (int) ((seconds == null ? 1.6F : (float) ItemWire.number(seconds)) * 20.0F);
        }
        return all.get("minecraft:blocks_attacks") != null || all.get("minecraft:kinetic_weapon") != null ? 72000 : 0;
    }

    static void unset(StackImpl stack, DataComponentType type) {
        patch(stack, key(type), null, false);
    }

    static void reset(StackImpl stack, DataComponentType type) {
        patch(stack, key(type), null, true);
    }

    static void set(StackImpl stack, DataComponentType type, Object value) {
        com.google.common.base.Preconditions.checkArgument(value != null, "value cannot be null");
        patch(stack, key(type), tag(type, value), false);
    }

    private static Tag tag(DataComponentType type, Object value) {
        if (type == DataComponentTypes.CUSTOM_NAME || type == DataComponentTypes.ITEM_NAME) {
            return ItemNbtCodec.componentToTag((Component) value);
        }
        if (ComponentCodec.knows(type)) {
            return ComponentCodec.write(type, value);
        }
        if (value instanceof Integer n && type != DataComponentTypes.ENCHANTABLE) {
            return IntTag.valueOf(n);
        }
        if (value instanceof Boolean b) {
            return ByteTag.valueOf(b.booleanValue());
        }
        if (value instanceof Key k) {
            return StringTag.valueOf(k.asString());
        }
        if (value instanceof ItemRarity rarity) {
            return StringTag.valueOf(rarity.name().toLowerCase(java.util.Locale.ROOT));
        }
        CompoundTag out = new CompoundTag();
        if (value instanceof io.papermc.paper.datacomponent.item.ItemLore lore) {
            ListTag list = new ListTag();
            lore.lines().forEach(l -> list.add(ItemNbtCodec.componentToTag(l)));
            return list;
        }
        if (value instanceof io.papermc.paper.datacomponent.item.ItemEnchantments enchantments) {
            enchantments.enchantments().forEach((e, level) -> out.putInt(e.getKey().toString(), level));
            return out;
        }
        if (value instanceof io.papermc.paper.datacomponent.item.DyedItemColor dyed) {
            return IntTag.valueOf(dyed.color().asRGB());
        }
        if (value instanceof io.papermc.paper.datacomponent.item.MapId map) {
            return IntTag.valueOf(map.id());
        }
        if (value instanceof io.papermc.paper.datacomponent.item.Enchantable enchantable) {
            out.putInt("value", enchantable.value());
            return out;
        }
        if (value instanceof io.papermc.paper.datacomponent.item.OminousBottleAmplifier bottle) {
            return IntTag.valueOf(bottle.amplifier());
        }
        if (value instanceof io.papermc.paper.datacomponent.item.UseRemainder remainder) {
            return ItemWire.stackTag(remainder.transformInto());
        }
        if (value instanceof io.papermc.paper.datacomponent.item.BundleContents bundle) {
            return stacks(bundle.contents());
        }
        if (value instanceof io.papermc.paper.datacomponent.item.ChargedProjectiles charged) {
            return stacks(charged.projectiles());
        }
        if (value instanceof io.papermc.paper.datacomponent.item.FoodProperties food) {
            out.putInt("nutrition", food.nutrition());
            out.put("saturation", FloatTag.valueOf(food.saturation()));
            out.putBoolean("can_always_eat", food.canAlwaysEat());
            return out;
        }
        if (value instanceof CustomModelData model) {
            ListTag floats = new ListTag();
            model.floats().forEach(f -> floats.add(FloatTag.valueOf(f)));
            ListTag flags = new ListTag();
            model.flags().forEach(f -> flags.add(ByteTag.valueOf(f.booleanValue())));
            ListTag strings = new ListTag();
            model.strings().forEach(s -> strings.add(StringTag.valueOf(s)));
            ListTag colors = new ListTag();
            model.colors().forEach(c -> colors.add(IntTag.valueOf(c.asRGB())));
            out.put("floats", floats);
            out.put("flags", flags);
            out.put("strings", strings);
            out.put("colors", colors);
            return out;
        }
        Tag tag = ComponentCodec.write(type, value);
        if (tag == null) {
            throw new UnsupportedOperationException("chunkwake: setData(" + key(type) + ")");
        }
        return tag;
    }

    private static ListTag stacks(List<ItemStack> items) {
        ListTag list = new ListTag();
        for (ItemStack item : items) {
            CompoundTag tag = ItemWire.stackTag(item);
            if (tag != null) {
                list.add(tag);
            }
        }
        return list;
    }

    static void setMarker(StackImpl stack, DataComponentType type) {
        patch(stack, key(type), new CompoundTag(), false);
    }

    @SuppressWarnings("unchecked")
    static <T> T get(StackImpl stack, DataComponentType.Valued<T> type) {
        Tag value = effective(stack).get(key(type));
        return value == null ? null : (T) value(type, value);
    }

    private static Object value(DataComponentType type, Tag tag) {
        DataComponentType t = type;
        if (t == DataComponentTypes.DAMAGE || t == DataComponentTypes.MAX_DAMAGE
                || t == DataComponentTypes.MAX_STACK_SIZE || t == DataComponentTypes.REPAIR_COST) {
            return (int) ItemWire.number(tag);
        }
        if (t == DataComponentTypes.ENCHANTMENT_GLINT_OVERRIDE) {
            return ItemWire.number(tag) != 0;
        }
        if (t == DataComponentTypes.CUSTOM_NAME || t == DataComponentTypes.ITEM_NAME) {
            return ItemNbtCodec.tagToComponent(tag);
        }
        if (t == DataComponentTypes.ITEM_MODEL || t == DataComponentTypes.TOOLTIP_STYLE) {
            return Key.key(((StringTag) tag).getAsString());
        }
        if (t == DataComponentTypes.RARITY) {
            return ItemRarity.valueOf(((StringTag) tag).getAsString().toUpperCase(java.util.Locale.ROOT));
        }
        if (t == DataComponentTypes.LORE) {
            return ItemComponents.lore().lines(((ListTag) tag).stream()
                    .map(ItemNbtCodec::tagToComponent).toList()).build();
        }
        if (t == DataComponentTypes.ENCHANTMENTS || t == DataComponentTypes.STORED_ENCHANTMENTS) {
            var builder = ItemComponents.enchantments();
            CompoundTag levels = (CompoundTag) tag;
            for (String name : levels.keySet()) {
                Enchantment e = org.bukkit.Registry.ENCHANTMENT.get(NamespacedKey.fromString(name));
                if (e != null) {
                    builder.add(e, (int) ItemWire.number(levels.get(name)));
                }
            }
            return builder.build();
        }
        if (t == DataComponentTypes.DYED_COLOR) {
            return ItemComponents.dyedItemColor().color(Color.fromRGB((int) ItemWire.number(tag) & 0xffffff)).build();
        }
        if (t == DataComponentTypes.MAP_ID) {
            return ItemComponents.mapId((int) ItemWire.number(tag));
        }
        if (t == DataComponentTypes.ENCHANTABLE) {
            return ItemComponents.enchantable((int) ItemWire.number(((CompoundTag) tag).get("value")));
        }
        if (t == DataComponentTypes.OMINOUS_BOTTLE_AMPLIFIER) {
            return ItemComponents.ominousBottleAmplifier((int) ItemWire.number(tag));
        }
        if (t == DataComponentTypes.USE_REMAINDER) {
            return ItemComponents.useRemainder(ItemWire.stack((CompoundTag) tag));
        }
        if (t == DataComponentTypes.BUNDLE_CONTENTS || t == DataComponentTypes.CHARGED_PROJECTILES) {
            List<ItemStack> items = ((ListTag) tag).stream()
                    .map(e -> ItemWire.stack((CompoundTag) e)).toList();
            return t == DataComponentTypes.BUNDLE_CONTENTS
                    ? ItemComponents.bundleContents().addAll(items).build()
                    : ItemComponents.chargedProjectiles().addAll(items).build();
        }
        CompoundTag c = tag instanceof CompoundTag compound ? compound : null;
        if (t == DataComponentTypes.FOOD) {
            return ItemComponents2.food().nutrition((int) ItemWire.number(c.get("nutrition")))
                    .saturation((float) ItemWire.number(c.get("saturation")))
                    .canAlwaysEat(c.get("can_always_eat") != null && ItemWire.number(c.get("can_always_eat")) != 0)
                    .build();
        }
        if (t == DataComponentTypes.CUSTOM_MODEL_DATA) {
            var builder = ItemComponents.customModelData();
            if (c.get("floats") instanceof ListTag l) {
                l.forEach(e -> builder.addFloat((float) ItemWire.number(e)));
            }
            if (c.get("flags") instanceof ListTag l) {
                l.forEach(e -> builder.addFlag(ItemWire.number(e) != 0));
            }
            if (c.get("strings") instanceof ListTag l) {
                l.forEach(e -> builder.addString(((StringTag) e).getAsString()));
            }
            if (c.get("colors") instanceof ListTag l) {
                l.forEach(e -> builder.addColor(Color.fromRGB((int) ItemWire.number(e) & 0xffffff)));
            }
            return builder.build();
        }
        return ComponentCodec.read(type, tag);
    }
}
