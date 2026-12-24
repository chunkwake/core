package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.regex.Pattern;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import org.bukkit.Color;
import org.bukkit.DyeColor;
import org.bukkit.FireworkEffect;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeModifier;
import org.bukkit.configuration.file.YamlConfiguration;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.EquipmentSlotGroup;
import org.bukkit.inventory.ItemFlag;
import org.bukkit.inventory.ItemRarity;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.*;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;

/** Вид меты по материалу и круговые переносы: строка Rust и YAML плагинов. */
@SuppressWarnings("deprecation")
class ItemMetaKindsTest {
    @BeforeAll
    static void server() {
        RegistriesTest.vanillaSourceIfPresent();
        ChunkwakeServer server = new ChunkwakeServer(Path.of("world"));
        if (org.bukkit.Bukkit.getServer() == null) {
            org.bukkit.Bukkit.setServer(server.api);
        }
        ItemMetaSerialization.register();
    }

    private static final List<Object[]> TABLE = List.of(
            row("WRITTEN_BOOK|WRITABLE_BOOK", BookMeta.class),
            row("(CREEPER|DRAGON|PIGLIN|PLAYER|ZOMBIE)_HEAD|(WITHER_)?SKELETON_SKULL", SkullMeta.class),
            row("(CHAINMAIL|DIAMOND|GOLDEN|IRON|NETHERITE|COPPER)_(HELMET|CHESTPLATE|LEGGINGS|BOOTS)|TURTLE_HELMET",
                    ArmorMeta.class),
            row("LEATHER_(HELMET|CHESTPLATE|LEGGINGS|BOOTS)|WOLF_ARMOR", ColorableArmorMeta.class),
            row("LEATHER_HORSE_ARMOR", LeatherArmorMeta.class),
            row("(SPLASH_|LINGERING_)?POTION|TIPPED_ARROW", PotionMeta.class),
            row("FILLED_MAP", MapMeta.class),
            row("FIREWORK_ROCKET", FireworkMeta.class),
            row("FIREWORK_STAR", FireworkEffectMeta.class),
            row("ENCHANTED_BOOK", EnchantmentStorageMeta.class),
            row(".*_BANNER", BannerMeta.class),
            row(".*_SPAWN_EGG", SpawnEggMeta.class),
            row("ARMOR_STAND", com.destroystokyo.paper.inventory.meta.ArmorStandMeta.class),
            row("KNOWLEDGE_BOOK", KnowledgeBookMeta.class),
            row("SHIELD", ShieldMeta.class),
            row("TROPICAL_FISH_BUCKET", TropicalFishBucketMeta.class),
            row("AXOLOTL_BUCKET", AxolotlBucketMeta.class),
            row("CROSSBOW", CrossbowMeta.class),
            row("SUSPICIOUS_STEW", SuspiciousStewMeta.class),
            row("COMPASS", CompassMeta.class),
            row("(.*_)?BUNDLE", BundleMeta.class),
            row("GOAT_HORN", MusicInstrumentMeta.class),
            row("OMINOUS_BOTTLE", OminousBottleMeta.class),
            row("CHEST|BARREL|FURNACE|(.*_)?SHULKER_BOX|SPAWNER|.*_SIGN|BEEHIVE|JUKEBOX|HOPPER", BlockStateMeta.class));

    private static Object[] row(String regex, Class<?> type) {
        return new Object[] {Pattern.compile(regex), type};
    }

    private static List<Material> items() {
        List<Material> out = new ArrayList<>();
        for (Material m : Material.values()) {
            if (!m.name().startsWith("LEGACY_") && !m.name().endsWith("AIR")
                    && !ItemDefaults.of(m).entrySet().isEmpty()) {
                out.add(m);
            }
        }
        return out;
    }

    @Test
    void everyItemHasThePaperMetaInterface() {
        List<Material> items = items();
        assertTrue(items.size() > 1500, "items: " + items.size());
        List<String> wrong = new ArrayList<>();
        for (Material material : items) {
            ItemMeta meta = new StackImpl(material, 1).getItemMeta();
            Class<?> expected = null;
            for (Object[] row : TABLE) {
                if (((Pattern) row[0]).matcher(material.name()).matches()) {
                    expected = (Class<?>) row[1];
                }
            }
            if (expected != null && !expected.isInstance(meta)) {
                wrong.add(material + " is not " + expected.getSimpleName());
            }
            for (Object[] row : TABLE) {
                Class<?> other = (Class<?>) row[1];
                if (other != BlockStateMeta.class && other.isInstance(meta) && (expected == null || !other.isAssignableFrom(expected))) {
                    wrong.add(material + " must not be " + other.getSimpleName());
                }
            }
        }
        assertEquals(List.of(), wrong);
    }

    @Test
    void everyItemSurvivesCloneLineAndYaml() throws Exception {
        for (Material material : items()) {
            StackImpl stack = new StackImpl(material, 1);
            ItemMeta meta = stack.getItemMeta();
            meta.setDisplayName("§aName");
            assertEquals(meta, meta.clone(), material.name());
            assertEquals(meta.getClass(), meta.clone().getClass(), material.name());
            stack.setItemMeta(meta);
            assertEquals(stack, StackImpl.parse(StackImpl.line(stack)), material.name());
            assertEquals(stack, yaml(stack), material.name());
        }
    }

    private static ItemStack yaml(ItemStack stack) throws Exception {
        YamlConfiguration out = new YamlConfiguration();
        out.set("item", stack);
        YamlConfiguration in = new YamlConfiguration();
        in.loadFromString(out.saveToString());
        ItemStack back = in.getItemStack("item");
        assertNotNull(back, out.saveToString());
        return back;
    }

    private static void roundTrip(ItemStack stack) throws Exception {
        String line = StackImpl.line(stack);
        assertEquals(stack, StackImpl.parse(line), line);
        assertEquals(stack, yaml(stack), line);
        YamlConfiguration out = new YamlConfiguration();
        out.set("meta", stack.getItemMeta());
        YamlConfiguration in = new YamlConfiguration();
        in.loadFromString(out.saveToString());
        assertEquals(stack.getItemMeta(), in.get("meta"), out.saveToString());
    }

    @Test
    void commonComponentsRoundTrip() throws Exception {
        StackImpl stack = new StackImpl(Material.DIAMOND_SWORD, 1);
        ItemMeta meta = stack.getItemMeta();
        meta.displayName(Component.text("Blade", NamedTextColor.RED));
        meta.lore(List.of(Component.text("one"), Component.text("two", NamedTextColor.GOLD)));
        meta.setItemName("item");
        meta.addEnchant(Enchantment.SHARPNESS, 10, true);
        meta.setUnbreakable(true);
        meta.addItemFlags(ItemFlag.HIDE_ENCHANTS, ItemFlag.HIDE_ADDITIONAL_TOOLTIP);
        meta.setCustomModelData(7);
        meta.setEnchantable(5);
        meta.setRarity(ItemRarity.EPIC);
        meta.setMaxStackSize(16);
        meta.setEnchantmentGlintOverride(true);
        meta.setItemModel(NamespacedKey.minecraft("stick"));
        meta.setTooltipStyle(NamespacedKey.fromString("x:y"));
        meta.setGlider(true);
        meta.setFireResistant(true);
        meta.setHideTooltip(true);
        ((Repairable) meta).setRepairCost(3);
        ((Damageable) meta).setDamage(12);
        ((Damageable) meta).setMaxDamage(100);
        var food = meta.getFood();
        food.setNutrition(4);
        food.setSaturation(1.5f);
        food.setCanAlwaysEat(true);
        meta.setFood(food);
        var cooldown = meta.getUseCooldown();
        cooldown.setCooldownSeconds(2.5f);
        cooldown.setCooldownGroup(NamespacedKey.fromString("p:g"));
        meta.setUseCooldown(cooldown);
        var tool = meta.getTool();
        tool.setDefaultMiningSpeed(3f);
        tool.setDamagePerBlock(2);
        tool.addRule(Material.STONE, 9f, true);
        meta.setTool(tool);
        var equippable = meta.getEquippable();
        equippable.setSlot(EquipmentSlot.CHEST);
        equippable.setDispensable(false);
        equippable.setModel(NamespacedKey.fromString("a:b"));
        meta.setEquippable(equippable);
        var song = meta.getJukeboxPlayable();
        song.setSongKey(NamespacedKey.minecraft("cat"));
        meta.setJukeboxPlayable(song);
        meta.setUseRemainder(new StackImpl(Material.BOWL, 2));
        meta.addAttributeModifier(Attribute.ATTACK_DAMAGE, new AttributeModifier(NamespacedKey.fromString("p:dmg"),
                2.0, AttributeModifier.Operation.ADD_NUMBER, EquipmentSlotGroup.MAINHAND));
        meta.setPlaceableKeys(List.of(NamespacedKey.minecraft("stone")));
        meta.getPersistentDataContainer().set(NamespacedKey.fromString("p:k"),
                org.bukkit.persistence.PersistentDataType.INTEGER, 42);
        stack.setItemMeta(meta);
        roundTrip(stack);

        ItemMeta back = stack.getItemMeta();
        assertEquals(4, back.getFood().getNutrition());
        assertEquals(2.5f, back.getUseCooldown().getCooldownSeconds());
        assertEquals(9f, back.getTool().getRules().get(0).getSpeed());
        assertEquals(EquipmentSlot.CHEST, back.getEquippable().getSlot());
        assertFalse(back.getEquippable().isDispensable());
        assertEquals("minecraft:cat", back.getJukeboxPlayable().getSongKey().toString());
        assertEquals(Material.BOWL, back.getUseRemainder().getType());
        assertEquals(2, back.getUseRemainder().getAmount());
        assertTrue(back.hasItemFlag(ItemFlag.HIDE_ENCHANTS));
        assertFalse(back.hasItemFlag(ItemFlag.HIDE_DYE));
        assertEquals(1, back.getAttributeModifiers(EquipmentSlot.HAND).size());
        assertTrue(back.getAttributeModifiers(EquipmentSlot.FEET).isEmpty());
        assertEquals(42, back.getPersistentDataContainer().get(NamespacedKey.fromString("p:k"),
                org.bukkit.persistence.PersistentDataType.INTEGER));
        assertEquals(16, stack.getMaxStackSize());
        assertTrue(back.getAsComponentString().contains("minecraft:food="), back.getAsComponentString());
    }

    /** Строки в том виде, в каком их возвращает Rust: явные null и номер слота мешка. */
    @Test
    void rustSpellingEqualsOurs() {
        StackImpl stick = new StackImpl(Material.STICK, 1);
        ItemMeta meta = stick.getItemMeta();
        var cooldown = meta.getUseCooldown();
        cooldown.setCooldownSeconds(3f);
        meta.setUseCooldown(cooldown);
        stick.setItemMeta(meta);
        assertEquals(stick, StackImpl.parse(
                "minecraft:stick 1 {\"use_cooldown\":{\"group\":null,\"seconds_bits\":1077936128}}"));

        StackImpl bundle = new StackImpl(Material.BUNDLE, 1);
        BundleMeta items = (BundleMeta) bundle.getItemMeta();
        items.addItem(new StackImpl(Material.ARROW, 3));
        bundle.setItemMeta(items);
        int arrow = ItemWire.itemId(Material.ARROW);
        assertEquals(bundle, StackImpl.parse("minecraft:bundle 1 {\"bundle\":[{\"count\":3,\"damage\":0,\"extra\":0,"
                + "\"item\":" + arrow + "}],\"bundle_selected\":-1}"));
    }

    @Test
    void absentValuesAndRemovals() {
        ItemMeta meta = new StackImpl(Material.STICK, 1).getItemMeta();
        assertNull(meta.getAttributeModifiers());
        assertNull(meta.lore());
        assertFalse(meta.hasFood());
        meta.addAttributeModifier(Attribute.ARMOR, new AttributeModifier(NamespacedKey.fromString("p:a"), 1,
                AttributeModifier.Operation.ADD_NUMBER, EquipmentSlotGroup.ANY));
        assertTrue(meta.removeAttributeModifier(Attribute.ARMOR));
        assertFalse(meta.hasAttributeModifiers());
        meta.addItemFlags(ItemFlag.values());
        meta.removeItemFlags(ItemFlag.values());
        assertTrue(meta.getItemFlags().isEmpty());
        assertEquals(new StackImpl(Material.STICK, 1).getItemMeta(), meta);
    }

    private static ItemStack with(Material material, java.util.function.Consumer<ItemMeta> edit) {
        StackImpl stack = new StackImpl(material, 1);
        ItemMeta meta = stack.getItemMeta();
        edit.accept(meta);
        stack.setItemMeta(meta);
        return stack;
    }

    @Test
    void specialMetasRoundTrip() throws Exception {
        ItemStack arrow = with(Material.ARROW, m -> m.setDisplayName("a"));
        List<ItemStack> stacks = List.of(
                with(Material.POTION, m -> {
                    PotionMeta p = (PotionMeta) m;
                    p.setBasePotionType(org.bukkit.potion.PotionType.SWIFTNESS);
                    p.setColor(Color.RED);
                    p.addCustomEffect(new org.bukkit.potion.PotionEffect(
                            org.bukkit.potion.PotionEffectType.SPEED, 200, 1), true);
                }),
                with(Material.SUSPICIOUS_STEW, m -> ((SuspiciousStewMeta) m).addCustomEffect(
                        new org.bukkit.potion.PotionEffect(org.bukkit.potion.PotionEffectType.BLINDNESS, 100, 0), true)),
                with(Material.FIREWORK_ROCKET, m -> {
                    ((FireworkMeta) m).setPower(2);
                    ((FireworkMeta) m).addEffect(FireworkEffect.builder().withColor(Color.BLUE).trail(true).build());
                }),
                with(Material.FIREWORK_STAR, m -> ((FireworkEffectMeta) m).setEffect(
                        FireworkEffect.builder().withColor(Color.LIME).withFade(Color.RED).build())),
                with(Material.WRITTEN_BOOK, m -> {
                    BookMeta b = (BookMeta) m;
                    b.setTitle("T");
                    b.setAuthor("A");
                    b.addPage("§cpage");
                }),
                with(Material.WRITABLE_BOOK, m -> ((BookMeta) m).addPage("draft")),
                with(Material.ENCHANTED_BOOK, m -> ((EnchantmentStorageMeta) m)
                        .addStoredEnchant(Enchantment.MENDING, 1, false)),
                with(Material.LEATHER_HELMET, m -> ((LeatherArmorMeta) m).setColor(Color.PURPLE)),
                with(Material.IRON_CHESTPLATE, m -> ((ArmorMeta) m).setTrim(new org.bukkit.inventory.meta.trim.ArmorTrim(
                        org.bukkit.inventory.meta.trim.TrimMaterial.GOLD,
                        org.bukkit.inventory.meta.trim.TrimPattern.COAST))),
                with(Material.SHIELD, m -> {
                    ((ShieldMeta) m).setBaseColor(DyeColor.RED);
                    ((ShieldMeta) m).addPattern(new org.bukkit.block.banner.Pattern(DyeColor.BLUE,
                            org.bukkit.block.banner.PatternType.CROSS));
                }),
                with(Material.BUNDLE, m -> ((BundleMeta) m).addItem(arrow)),
                with(Material.CROSSBOW, m -> ((CrossbowMeta) m).addChargedProjectile(arrow)),
                with(Material.KNOWLEDGE_BOOK, m -> ((KnowledgeBookMeta) m).addRecipe(NamespacedKey.minecraft("torch"))),
                with(Material.OMINOUS_BOTTLE, m -> ((OminousBottleMeta) m).setAmplifier(3)),
                with(Material.AXOLOTL_BUCKET, m -> ((AxolotlBucketMeta) m)
                        .setVariant(org.bukkit.entity.Axolotl.Variant.BLUE)),
                with(Material.TROPICAL_FISH_BUCKET, m -> {
                    ((TropicalFishBucketMeta) m).setBodyColor(DyeColor.LIME);
                    ((TropicalFishBucketMeta) m).setPattern(org.bukkit.entity.TropicalFish.Pattern.FLOPPER);
                }),
                with(Material.FILLED_MAP, m -> {
                    ((MapMeta) m).setMapId(5);
                    ((MapMeta) m).setColor(Color.AQUA);
                }),
                with(Material.COMPASS, m -> ((CompassMeta) m).setLodestoneTracked(false)),
                with(Material.ARMOR_STAND, m -> {
                    ((com.destroystokyo.paper.inventory.meta.ArmorStandMeta) m).setSmall(true);
                    ((com.destroystokyo.paper.inventory.meta.ArmorStandMeta) m).setShowArms(true);
                }),
                with(Material.PIG_SPAWN_EGG, m -> ((SpawnEggMeta) m)
                        .setCustomSpawnedType(org.bukkit.entity.EntityType.ZOMBIE)),
                with(Material.PLAYER_HEAD, m -> {
                    var profile = new ProfileImpl(java.util.UUID.fromString("0b8f6d4c-0000-4000-8000-0000000000aa"),
                            "Notch");
                    profile.setProperty(new com.destroystokyo.paper.profile.ProfileProperty("textures", "abc", "sig"));
                    ((SkullMeta) m).setPlayerProfile(profile);
                }));
        for (ItemStack stack : stacks) {
            assertTrue(stack.hasItemMeta(), stack.getType().name());
            roundTrip(stack);
        }
        BundleMeta bundle = (BundleMeta) stacks.get(10).getItemMeta();
        assertEquals(arrow, bundle.getItems().get(0));
        SkullMeta head = (SkullMeta) stacks.get(stacks.size() - 1).getItemMeta();
        assertEquals("Notch", head.getOwner());
        assertEquals("abc", head.getPlayerProfile().getProperties().iterator().next().getValue());
        var stand = (com.destroystokyo.paper.inventory.meta.ArmorStandMeta) stacks.get(18).getItemMeta();
        assertTrue(stand.isSmall() && stand.shouldShowArms() && !stand.isMarker());
        assertEquals(org.bukkit.entity.EntityType.ZOMBIE,
                ((SpawnEggMeta) stacks.get(19).getItemMeta()).getCustomSpawnedType());
    }

    /** EconomyShopGUI подменяет профиль в поле меты: подмена доходит до предмета. */
    @Test
    void replacedSkullProfileFieldReachesTheStack() {
        StackImpl head = new StackImpl(Material.PLAYER_HEAD, 1);
        SkullMetaImpl meta = (SkullMetaImpl) head.getItemMeta();
        var profile = new com.mojang.authlib.GameProfile(java.util.UUID.randomUUID(), "Swapped");
        meta.profile.profile = profile;
        head.setItemMeta(meta);
        assertEquals("Swapped", ((SkullMeta) head.getItemMeta()).getOwner());
    }
}
