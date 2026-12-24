package dev.chunkwake.eventprobe;

import java.io.File;
import java.util.function.Consumer;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import org.bukkit.Bukkit;
import org.bukkit.Color;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.World;
import org.bukkit.configuration.file.YamlConfiguration;
import org.bukkit.entity.AbstractArrow;
import org.bukkit.entity.ArmorStand;
import org.bukkit.entity.BlockDisplay;
import org.bukkit.entity.Entity;
import org.bukkit.entity.EntityType;
import org.bukkit.entity.Interaction;
import org.bukkit.entity.Item;
import org.bukkit.entity.Mob;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeModifier;
import org.bukkit.inventory.EquipmentSlotGroup;
import org.bukkit.entity.ItemDisplay;
import org.bukkit.entity.TextDisplay;
import org.bukkit.inventory.ItemStack;
import org.bukkit.persistence.PersistentDataType;
import org.bukkit.plugin.Plugin;
import org.bukkit.util.Transformation;
import org.bukkit.util.Vector;
import org.joml.Quaternionf;
import org.joml.Vector3f;

/**
 * UUID, имя, метки, PDC и общие флаги сущностей переживают перезапуск.
 * {@code save} создаёт набор и записывает UUID в {@code persist.yml},
 * {@code loaded} находит его в мире и сверяет.
 */
final class PersistCheck {
    private static final EntityType[] KINDS = {EntityType.ARMOR_STAND, EntityType.OAK_BOAT, EntityType.MINECART,
        EntityType.COW, EntityType.HORSE, EntityType.VILLAGER, EntityType.ITEM, EntityType.TEXT_DISPLAY, EntityType.BLOCK_DISPLAY,
        EntityType.ITEM_DISPLAY, EntityType.INTERACTION, EntityType.TRIDENT};
    private static final Component NAME = Component.text("Имя", NamedTextColor.RED);

    private final NamespacedKey key;
    private final Consumer<String> out;
    private int bad;
    private int total;

    private PersistCheck(Plugin plugin, Consumer<String> out) {
        this.key = new NamespacedKey(plugin, "mark");
        this.out = out;
    }

    static void run(Plugin plugin, boolean save, Consumer<String> out) {
        PersistCheck check = new PersistCheck(plugin, out);
        File file = new File(plugin.getDataFolder(), "persist.yml");
        World world = Bukkit.getWorlds().get(0);
        try {
            if (save) {
                YamlConfiguration made = new YamlConfiguration();
                check.make(world, made);
                made.save(file);
            } else {
                check.verify(world, YamlConfiguration.loadConfiguration(file));
            }
        } catch (Throwable t) {
            check.same("persist", "без исключений", t + " @ " + t.getStackTrace()[0]);
        }
        out.accept("done " + check.total + " bad " + check.bad);
    }

    private void same(String what, Object want, Object got) {
        total++;
        boolean ok = java.util.Objects.equals(want, got);
        bad += ok ? 0 : 1;
        out.accept(ok ? "ok " + what : "BAD " + what + ": ждали " + want + ", получили " + got);
    }

    private Location spot(World world, int i) {
        return new Location(world, 2.5 + i % 4 * 2, 100, 2.5 + i / 4 * 2);
    }

    private void make(World world, YamlConfiguration made) {
        for (int i = 0; i < KINDS.length; i++) {
            Location at = spot(world, i);
            Entity e = KINDS[i] == EntityType.ITEM ? world.dropItem(at, new ItemStack(Material.DIAMOND, 7))
                    : world.spawnEntity(at, KINDS[i]);
            dress(e);
            made.set(KINDS[i].name(), e.getUniqueId().toString());
            verify(e, "сразу " + KINDS[i]);
        }
        Entity temporary = world.spawnEntity(spot(world, KINDS.length), EntityType.TEXT_DISPLAY);
        temporary.setPersistent(false);
        temporary.addScoreboardTag("temporary");
        same("временная", false, temporary.isPersistent());
    }

    private void dress(Entity e) {
        e.setGravity(false);
        e.customName(NAME);
        e.setCustomNameVisible(true);
        e.setGlowing(true);
        e.setInvulnerable(true);
        e.setSilent(true);
        e.addScoreboardTag("kept");
        e.getPersistentDataContainer().set(key, PersistentDataType.STRING, e.getType().name());
        switch (e) {
            case org.bukkit.entity.Minecart cart -> {
                cart.setDisplayBlockData(Bukkit.createBlockData("minecraft:furnace[facing=west,lit=true]"));
                cart.setDisplayBlockOffset(11);
            }
            case Item item -> {
                item.setPickupDelay(30000);
                item.setVelocity(new Vector());
                item.teleport(item.getLocation().toBlockLocation().add(0.5, 0, 0.5));
            }
            case ArmorStand s -> {
                s.setInvisible(true);
                s.setMarker(true);
            }
            case TextDisplay t -> {
                t.text(Component.text("строка", NamedTextColor.GOLD));
                t.setBackgroundColor(Color.fromARGB(40, 1, 2, 3));
                t.setSeeThrough(true);
                t.setLineWidth(77);
            }
            case BlockDisplay b -> {
                b.setBlock(Bukkit.createBlockData("minecraft:oak_stairs[facing=east,half=top]"));
                b.setTransformation(new Transformation(new Vector3f(1, 2, 3), new Quaternionf(0, 0, 0, 1),
                        new Vector3f(0.5f, 2, 1), new Quaternionf(0, 0, 0, 1)));
            }
            case ItemDisplay d -> d.setItemStack(new ItemStack(Material.STICK, 3));
            case Interaction n -> {
                n.setInteractionHeight(3);
                n.setResponsive(true);
            }
            case AbstractArrow a -> a.setVelocity(new Vector());
            case Mob m when !(m instanceof org.bukkit.entity.Villager) -> {
                out.accept("ok наряжаем " + m.getType());
                m.getAttribute(Attribute.MAX_HEALTH).setBaseValue(55);
                m.getAttribute(Attribute.MOVEMENT_SPEED).addModifier(new AttributeModifier(key, 0.5,
                        AttributeModifier.Operation.ADD_SCALAR, EquipmentSlotGroup.ANY));
                m.getAttribute(Attribute.ARMOR).addTransientModifier(new AttributeModifier(key, 3,
                        AttributeModifier.Operation.ADD_NUMBER, EquipmentSlotGroup.ANY));
                m.setHealth(50);
            }
            default -> { }
        }
    }

    private void verify(World world, YamlConfiguration made) {
        for (EntityType kind : KINDS) {
            java.util.UUID id = java.util.UUID.fromString(made.getString(kind.name(), ""));
            // Моб и прочие — под своим UUID; предмет, стрела — по метке.
            Entity e = kind == EntityType.ITEM || kind == EntityType.TRIDENT
                    ? world.getEntities().stream().filter(x -> x.getType() == kind
                            && x.getScoreboardTags().contains("kept")).findFirst().orElse(null)
                    : Bukkit.getEntity(id);
            same("найден " + kind, true, e != null);
            if (e != null) {
                verify(e, "после " + kind);
            }
            same("один " + kind, 1L, world.getEntities().stream().filter(x -> x.getType() == kind
                    && x.getScoreboardTags().contains("kept")).count());
        }
        same("временная не сохранилась", false, world.getEntities().stream()
                .anyMatch(x -> x.getScoreboardTags().contains("temporary")));
    }

    private void verify(Entity e, String what) {
        same(what + ": имя", NAME, e.customName() == null ? null : e.customName().compact());
        same(what + ": легаси-имя", "\u00a7cИмя", e.getCustomName());
        same(what + ": имя видно", true, e.isCustomNameVisible());
        same(what + ": светится", true, e.isGlowing());
        same(what + ": неуязвима", true, e.isInvulnerable());
        same(what + ": тихая", true, e.isSilent());
        same(what + ": висит", false, e.hasGravity());
        same(what + ": метка", true, e.getScoreboardTags().contains("kept"));
        same(what + ": PDC", e.getType().name(),
                e.getPersistentDataContainer().get(key, PersistentDataType.STRING));
        same(what + ": место", 100.0, (double) Math.round(e.getLocation().getY()));
        switch (e) {
            case org.bukkit.entity.Minecart cart -> same(what + ": блок", "minecraft:furnace[facing=west,lit=true] 11",
                    cart.getDisplayBlockData().getAsString() + " " + cart.getDisplayBlockOffset());
            case Item item -> same(what + ": стопка", new ItemStack(Material.DIAMOND, 7), item.getItemStack());
            case ArmorStand s -> same(what + ": вид", true, s.isMarker() && s.isInvisible());
            case TextDisplay t -> same(what + ": текст", "GOLD строка 40 77 true",
                    (NamedTextColor.GOLD.equals(t.text().color()) ? "GOLD " : "")
                            + net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer.plainText()
                                    .serialize(t.text())
                            + " " + t.getBackgroundColor().getAlpha() + " " + t.getLineWidth() + " "
                            + t.isSeeThrough());
            case BlockDisplay b -> {
                same(what + ": блок", Bukkit.createBlockData("minecraft:oak_stairs[facing=east,half=top]"),
                        b.getBlock());
                same(what + ": масштаб", new Vector3f(0.5f, 2, 1), b.getTransformation().getScale());
                same(what + ": сдвиг", new Vector3f(1, 2, 3), b.getTransformation().getTranslation());
            }
            case Mob m when !(m instanceof org.bukkit.entity.Villager) -> same(what + ": атрибуты", "55.0 50.0 1 "
                            + (what.startsWith("сразу") ? 1 : 0),
                    m.getMaxHealth() + " " + m.getHealth() + " "
                            + m.getAttribute(Attribute.MOVEMENT_SPEED).getModifiers().stream()
                                    .filter(x -> x.getKey().equals(key)).count() + " "
                            + m.getAttribute(Attribute.ARMOR).getModifiers().size());
            case ItemDisplay d -> same(what + ": предмет", new ItemStack(Material.STICK, 3), d.getItemStack());
            case Interaction n -> same(what + ": размер", "3.0 true",
                    n.getInteractionHeight() + " " + n.isResponsive());
            default -> { }
        }
    }
}
