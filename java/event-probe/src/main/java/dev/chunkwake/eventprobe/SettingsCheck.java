package dev.chunkwake.eventprobe;

import com.google.common.collect.LinkedHashMultimap;
import java.util.List;
import java.util.Map;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import org.bukkit.EntityEffect;
import org.bukkit.GameMode;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.WeatherType;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeModifier;
import org.bukkit.block.Block;
import org.bukkit.entity.Player;
import org.bukkit.entity.Zombie;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.EquipmentSlotGroup;
import org.bukkit.inventory.ItemStack;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;

/** Атрибуты предметов, мобов и игрока и личные настройки игрока. */
final class SettingsCheck {
    private static final NamespacedKey KEY = new NamespacedKey("eventprobe", "extra");

    private final Player player;
    private final Same same;
    private Block broken;
    private Zombie armored;
    private Zombie bare;
    private double before;

    interface Same {
        void check(String what, Object want, Object got);
    }

    SettingsCheck(Player player, Same same) {
        this.player = player;
        this.same = same;
    }

    void start() {
        attributes();
        mobs();
        speeds();
        world();
        list();
        packets();
        broken = player.getWorld().getBlockAt(9, 105, 9);
        broken.setType(Material.DIRT);
        same.check("breakBlock принят", true, player.breakBlock(broken));
        player.setSneaking(true);
        same.check("setSneaking", true, player.isSneaking());
    }

    private void attributes() {
        var health = player.getAttribute(Attribute.MAX_HEALTH);
        var ender = player.getEnderChest();
        ender.setItem(3, new ItemStack(Material.DIAMOND, 5));
        same.check("сундук Края", 5, player.getEnderChest().getItem(3).getAmount());
        same.check("тип сундука Края", org.bukkit.event.inventory.InventoryType.ENDER_CHEST, ender.getType());
        same.check("руки свободны", false, player.isHandRaised());
        same.check("не блокирует", false, player.isBlocking());
        var zombie = (org.bukkit.entity.Zombie) player.getWorld().spawnEntity(player.getLocation().add(0, 40, 0),
                org.bukkit.entity.EntityType.ZOMBIE);
        same.check("причина спавна", org.bukkit.event.entity.CreatureSpawnEvent.SpawnReason.CUSTOM,
                zombie.getEntitySpawnReason());
        same.check("убийцы нет", null, zombie.getKiller());
        zombie.damage(1, player);
        same.check("ранил игрок", player, zombie.getKiller());
        zombie.remove();
        same.check("максимум здоровья", 20.0, player.getMaxHealth());
        player.setMaxHealth(40);
        same.check("setMaxHealth", 40.0, player.getMaxHealth());
        player.setHealth(35);
        same.check("здоровье выше 20", 35.0, player.getHealth());
        health.addModifier(new AttributeModifier(KEY, 10, AttributeModifier.Operation.ADD_NUMBER,
                EquipmentSlotGroup.ANY));
        same.check("модификатор максимума", 50.0, player.getMaxHealth());
        same.check("значение атрибута", 50.0, health.getValue());
        same.check("модификатор виден", 1, health.getModifiers().size());

        // Свой модификатор предмета заменяет ванильные.
        ItemStack stick = new ItemStack(Material.STICK);
        var meta = stick.getItemMeta();
        var map = LinkedHashMultimap.<Attribute, AttributeModifier>create();
        map.put(Attribute.ATTACK_DAMAGE, new AttributeModifier(KEY, 9, AttributeModifier.Operation.ADD_NUMBER,
                EquipmentSlotGroup.MAINHAND));
        meta.setAttributeModifiers(map);
        stick.setItemMeta(meta);
        player.getInventory().setItem(7, stick);
        player.getInventory().setHeldItemSlot(7);
        same.check("урон палки с модификатором", 10.0, player.getAttribute(Attribute.ATTACK_DAMAGE).getValue());
        player.getInventory().setItem(7, new ItemStack(Material.DIAMOND_SWORD));
        same.check("урон меча", 7.0, player.getAttribute(Attribute.ATTACK_DAMAGE).getValue());
        same.check("скорость меча", 1.6,
                Math.round(player.getAttribute(Attribute.ATTACK_SPEED).getValue() * 100) / 100.0);
        same.check("период заряда", 12.5f, Math.round(player.getCooldownPeriod() * 100) / 100f);
        player.addPotionEffect(new PotionEffect(PotionEffectType.STRENGTH, 200, 1));
        same.check("Сила II", 13.0, player.getAttribute(Attribute.ATTACK_DAMAGE).getValue());
        player.removePotionEffect(PotionEffectType.STRENGTH);
        same.check("без Силы", 7.0, player.getAttribute(Attribute.ATTACK_DAMAGE).getValue());
        player.getInventory().setChestplate(new ItemStack(Material.DIAMOND_CHESTPLATE));
        same.check("броня нагрудника", "8.0 2.0", player.getAttribute(Attribute.ARMOR).getValue() + " "
                + player.getAttribute(Attribute.ARMOR_TOUGHNESS).getValue());
        player.getInventory().setChestplate(null);
        player.getInventory().setItem(7, null);
        player.getInventory().setHeldItemSlot(0);
    }

    private void mobs() {
        var at = player.getLocation().add(6, 0, 6);
        at.setY(110);
        armored = player.getWorld().spawn(at, Zombie.class, this::prepare);
        armored.getEquipment().setChestplate(new ItemStack(Material.NETHERITE_CHESTPLATE));
        bare = player.getWorld().spawn(at.clone().add(3, 0, 0), Zombie.class, this::prepare);
        armored.getAttribute(Attribute.MAX_HEALTH).setBaseValue(60);
        armored.setHealth(60);
        same.check("здоровье моба", "60.0 60.0", armored.getMaxHealth() + " " + armored.getHealth());
        before = bare.getHealth();
    }

    private void prepare(Zombie z) {
        z.setAI(false);
        z.setGravity(false);
        z.setAdult();
        z.getEquipment().clear();
        z.setRemoveWhenFarAway(false);
        // Днём зомби под открытым небом горят, и урон огня портит счёт.
        z.addPotionEffect(new PotionEffect(PotionEffectType.FIRE_RESISTANCE, 100000, 0));
    }

    private void speeds() {
        same.check("скорости по умолчанию", "0.2 0.1", player.getWalkSpeed() + " " + player.getFlySpeed());
        player.setWalkSpeed(0.4f);
        player.setFlySpeed(0.3f);
        same.check("скорости", "0.4 0.3", player.getWalkSpeed() + " " + player.getFlySpeed());
        same.check("скорость ходьбы в атрибуте", 0.2f,
                (float) player.getAttribute(Attribute.MOVEMENT_SPEED).getBaseValue());
        player.setWalkSpeed(0.2f);
        player.setAllowFlight(false);
        same.check("полёт запрещён", "false false", player.getAllowFlight() + " " + player.isFlying());
        same.check("setFlying без права", "IllegalArgumentException", thrown(() -> player.setFlying(true)));
        player.setAllowFlight(true);
        player.setFlying(true);
        same.check("летит", "true true", player.getAllowFlight() + " " + player.isFlying());
        same.check("скорость вне границ", "IllegalArgumentException", thrown(() -> player.setFlySpeed(2)));
    }

    private static String thrown(Runnable body) {
        try {
            body.run();
            return "";
        } catch (RuntimeException e) {
            return e.getClass().getSimpleName();
        }
    }

    private void world() {
        long day = player.getWorld().getFullTime();
        same.check("время мира", true, player.isPlayerTimeRelative() && player.getPlayerTimeOffset() == 0);
        player.setPlayerTime(6000, false);
        same.check("своё время", day - day % 24000 + 6000, player.getPlayerTime());
        same.check("время стоит", false, player.isPlayerTimeRelative());
        player.resetPlayerTime();
        same.check("время снова общее", true, player.isPlayerTimeRelative());
        player.setPlayerWeather(WeatherType.DOWNFALL);
        same.check("своя погода", WeatherType.DOWNFALL, player.getPlayerWeather());
        player.resetPlayerWeather();
        same.check("погода мира", null, player.getPlayerWeather());
    }

    private void list() {
        player.setDisplayName("\u00a7cГерой");
        same.check("имя в чате", "\u00a7cГерой", player.getDisplayName());
        same.check("таб-лист отдельно", player.getName(), player.getPlayerListName());
        player.playerListName(Component.text("Таб", NamedTextColor.GOLD));
        same.check("имя в таб-листе", "\u00a76Таб", player.getPlayerListName());
        player.setPlayerListName(null);
        same.check("имя сброшено", player.getName(), player.getPlayerListName());
        player.setPlayerListOrder(7);
        same.check("порядок", 7, player.getPlayerListOrder());
        player.setDisplayName(null);
        same.check("виден в списке", true, player.isListed(player));
    }

    private void packets() {
        var at = player.getLocation();
        player.sendBlockDamage(at, 0.5f);
        player.sendSignChange(at, new String[] {"a", "\u00a7cb", "", "d"});
        player.sendEquipmentChange(player, Map.of(EquipmentSlot.HEAD, new ItemStack(Material.PUMPKIN)));
        player.sendPotionEffectChange(player, new PotionEffect(PotionEffectType.GLOWING, 100, 0));
        player.sendPotionEffectChangeRemove(player, PotionEffectType.GLOWING);
        player.setCustomChatCompletions(List.of("раз", "два"));
        player.sendEntityEffect(EntityEffect.LOVE_HEARTS, player);
        player.storeCookie(KEY, new byte[] {1, 2, 3});
        player.lookAt(at.getX(), at.getY(), at.getZ() + 5, io.papermc.paper.entity.LookAnchor.EYES);
        player.setRotation(10, 20);
        player.updateCommands();
        player.sendMultiBlockChange(Map.of(at, Material.STONE.createBlockData()));
        player.setHealthScale(10);
        same.check("масштаб здоровья", "10.0 true", player.getHealthScale() + " " + player.isHealthScaled());
        player.setHealthScaled(false);
        same.check("чанк отправлен", true, player.isChunkSent(at.getChunk().getChunkKey()));
        player.playNote(at, org.bukkit.Instrument.PIANO, new org.bukkit.Note(5));
        player.chat("привет от плагина");
        player.setExperienceLevelAndProgress(100);
        same.check("опыт 100", 7, player.getLevel());
        var given = player.give(List.of(new ItemStack(Material.PAPER, 2)), false);
        same.check("give", "true true", given.leftovers().isEmpty() + " "
                + player.getInventory().contains(Material.PAPER, 2));
        player.getInventory().remove(Material.PAPER);
    }

    /** Удар по двум зомби: у одного броня. */
    void strike() {
        // `generic` броню не замечает (`#bypasses_armor`), удар моба — замечает.
        var blow = org.bukkit.damage.DamageSource.builder(org.bukkit.damage.DamageType.MOB_ATTACK).build();
        armored.damage(10, blow);
        bare.damage(10, blow);
        // У зомби 2 очка врождённой брони: 10 × (1 − 0.4/25).
        same.check("моб без брони", 9.8, Math.round((before - bare.getHealth()) * 10) / 10.0);
        same.check("броня моба гасит урон", true, armored.getHealth() > 60 - 8 && armored.getHealth() < 60);
        same.check("атрибут брони моба", 10.0, armored.getAttribute(Attribute.ARMOR).getValue());
        armored.remove();
        bare.remove();
    }

    void later() {
        same.check("breakBlock убрал блок", Material.AIR, broken.getType());
        strike();
        same.check("здоровье держится", true, player.getHealth() >= 35 && player.getHealth() < 40);
        same.check("присед сохранился", true, player.isSneaking());
        player.setSneaking(false);
        player.getAttribute(Attribute.MAX_HEALTH).removeModifier(KEY);
        player.resetMaxHealth();
        same.check("максимум сброшен", 20.0, player.getMaxHealth());
        same.check("здоровье срезано", true, player.getHealth() <= 20);
        player.setGameMode(GameMode.CREATIVE);
        same.check("креатив разрешает полёт", true, player.getAllowFlight());
        player.setGameMode(GameMode.SURVIVAL);
        same.check("выживание отнимает полёт", "false CREATIVE",
                player.getAllowFlight() + " " + player.getPreviousGameMode());
        player.setHealth(20);
    }
}
