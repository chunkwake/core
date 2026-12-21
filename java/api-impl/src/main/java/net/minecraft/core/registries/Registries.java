package net.minecraft.core.registries;

import net.minecraft.core.Registry;
import net.minecraft.resources.Identifier;
import net.minecraft.resources.ResourceKey;

/** Заглушка NMS {@code Registries}: ключи основных реестров. */
public final class Registries {
    /** Поле, которое ищет CraftEngine (RegistriesProxy#getAttribute). */
    public static final ResourceKey<Registry<Object>> attribute =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:attribute"));
    public static final ResourceKey<Registry<Object>> ATTRIBUTE = attribute;
    public static final ResourceKey<Registry<Object>> lootTable =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:loot_table"));
    public static final ResourceKey<Registry<Object>> LOOT_TABLE = lootTable;
    public static final ResourceKey<Registry<Object>> recipe =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:recipe"));
    public static final ResourceKey<Registry<Object>> RECIPE = recipe;
    public static final ResourceKey<Registry<Object>> fluid =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:fluid"));
    public static final ResourceKey<Registry<Object>> FLUID = fluid;
    public static final ResourceKey<Registry<Object>> entityType =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:entity_type"));
    public static final ResourceKey<Registry<Object>> ENTITY_TYPE = entityType;
    public static final ResourceKey<Registry<Object>> recipeType =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:recipe_type"));
    public static final ResourceKey<Registry<Object>> RECIPE_TYPE = recipeType;
    /** Поля 26.3, которые читают CraftEngine и Block-классы. */
    public static final ResourceKey<Registry<Object>> CONTEXT_KEY_SET =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:context_key_set"));
    public static final ResourceKey<Registry<Object>> DIALOG =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:dialog"));
    public static final ResourceKey<Registry<Object>> DIALOG_TYPE =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:dialog_type"));
    public static final ResourceKey<Registry<Object>> DIALOG_BODY_TYPE =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:dialog_body_type"));
    public static final ResourceKey<Registry<Object>> DIALOG_ACTION_TYPE =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:dialog_action_type"));
    public static final ResourceKey<Registry<Object>> INPUT_CONTROL_TYPE =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:input_control_type"));
    public static final ResourceKey<Registry<Object>> NUMBER_FORMAT_TYPE =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:number_format_type"));
    public static final ResourceKey<Registry<Object>> RECIPE_DISPLAY =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:recipe_display"));
    public static final ResourceKey<Registry<Object>> RECIPE_BOOK_CATEGORY =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:recipe_book_category"));
    public static final ResourceKey<Registry<Object>> SLOT_DISPLAY =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:slot_display"));
    public static final ResourceKey<Registry<Object>> particleType =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:particle_type"));
    public static final ResourceKey<Registry<Object>> PARTICLE_TYPE = particleType;
    public static final ResourceKey<Registry<Object>> dimension =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:dimension"));
    public static final ResourceKey<Registry<Object>> DIMENSION = dimension;
    public static final ResourceKey<Registry<Object>> soundEvent =
            ResourceKey.createRegistryKey(Identifier.parse("minecraft:sound_event"));
    public static final ResourceKey<Registry<Object>> SOUND_EVENT = soundEvent;

    public static final ResourceKey<Registry<Object>> BIOME =
            key("biome");
    public static final ResourceKey<Registry<Object>> DIMENSION_TYPE =
            key("dimension_type");
    public static final ResourceKey<Registry<Object>> BLOCK =
            key("block");
    public static final ResourceKey<Registry<Object>> ITEM =
            key("item");
    public static final ResourceKey<Registry<Object>> ROOT_REGISTRY_NAME = key("root");
    public static final ResourceKey<Registry<Object>> MOB_EFFECT = key("mob_effect");
    public static final ResourceKey<Registry<Object>> PLACED_FEATURE = key("worldgen/placed_feature");
    public static final ResourceKey<Registry<Object>> CONFIGURED_FEATURE = key("worldgen/configured_feature");

    public static final ResourceKey<Registry<Object>> FROG_VARIANT = key("frog_variant");
    public static final ResourceKey<Registry<Object>> CAT_VARIANT = key("cat_variant");
    public static final ResourceKey<Registry<Object>> WOLF_VARIANT = key("wolf_variant");
    public static final ResourceKey<Registry<Object>> PAINTING_VARIANT = key("painting_variant");
    public static final ResourceKey<Registry<Object>> VILLAGER_TYPE = key("villager_type");
    public static final ResourceKey<Registry<Object>> VILLAGER_PROFESSION =
            key("villager_profession");
    public static final ResourceKey<Registry<Object>> BANNER_PATTERN = key("banner_pattern");
    public static final ResourceKey<Registry<Object>> ENCHANTMENT = key("enchantment");
    public static final ResourceKey<Registry<Object>> JUKEBOX_SONG = key("jukebox_song");
    public static final ResourceKey<Registry<Object>> DAMAGE_TYPE = key("damage_type");
    public static final ResourceKey<Registry<Object>> TRIM_MATERIAL = key("trim_material");
    public static final ResourceKey<Registry<Object>> TRIM_PATTERN = key("trim_pattern");
    public static final ResourceKey<Registry<Object>> WORLDGEN_BIOME = key("worldgen/biome");

    public static final ResourceKey<Registry<Object>> PIG_VARIANT = key("pig_variant");
    public static final ResourceKey<Registry<Object>> COW_VARIANT = key("cow_variant");
    public static final ResourceKey<Registry<Object>> CHICKEN_VARIANT = key("chicken_variant");
    public static final ResourceKey<Registry<Object>> STRUCTURE = key("structure");
    public static final ResourceKey<Registry<Object>> STRUCTURE_SET = key("structure_set");
    public static final ResourceKey<Registry<Object>> TEMPLATE_POOL = key("template_pool");
    public static final ResourceKey<Registry<Object>> PROCESSOR_LIST = key("processor_list");
    public static final ResourceKey<Registry<Object>> NOISE = key("noise");
    public static final ResourceKey<Registry<Object>> DENSITY_FUNCTION = key("density_function");
    public static final ResourceKey<Registry<Object>> BIOME_SOURCE = key("worldgen/biome_source");
    public static final ResourceKey<Registry<Object>> PLACEMENT_MODIFIER = key("worldgen/placement_modifier_type");
    public static final ResourceKey<Registry<Object>> FEATURE = key("worldgen/feature");
    public static final ResourceKey<Registry<Object>> CARVER = key("worldgen/carver");

    private static ResourceKey<Registry<Object>> key(String name) {
        return ResourceKey.createRegistryKey(Identifier.parse("minecraft:" + name));
    }

    private Registries() {
    }
}
