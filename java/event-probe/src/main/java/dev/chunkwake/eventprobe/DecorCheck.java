package dev.chunkwake.eventprobe;

import java.util.function.Consumer;
import org.bukkit.Art;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.WorldCreator;
import org.bukkit.block.Biome;
import org.bukkit.block.Block;
import org.bukkit.block.BlockFace;
import org.bukkit.entity.ArmorStand;
import org.bukkit.entity.ItemFrame;
import org.bukkit.entity.Painting;
import org.bukkit.generator.ChunkGenerator;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.ItemStack;

/**
 * Плагин строит свой мир без игроков: стойки в броне, рамки, картины, биомы.
 * Второй вызов, через несколько секунд, читает его после выгрузки чанков.
 */
final class DecorCheck {
    private static final String NAME = "decor_check";
    private static final int CHUNKS = 6;
    private final Consumer<String> out;
    private int failed;

    private DecorCheck(Consumer<String> out) { this.out = out; }

    static void run(Consumer<String> out, boolean later) {
        DecorCheck check = new DecorCheck(out);
        World world = new WorldCreator(NAME).generator(new ChunkGenerator() { }).createWorld();
        if (later) check.readBack(world); else check.build(world);
        out.accept("decor " + (later ? "later" : "start") + ": failed " + check.failed);
    }

    private void same(String what, Object want, Object got) {
        if (!want.equals(got)) {
            failed++;
            out.accept("FAIL " + what + ": want " + want + ", got " + got);
        }
    }

    private void build(World world) {
        for (int c = 0; c < CHUNKS; c++) {
            world.getBlockAt(c * 16 + 5, 64, 5).setType(Material.GOLD_BLOCK, false);
            world.setBiome(c * 16 + 5, 65, 6, Biome.SNOWY_TAIGA);
            // Ячейка 4×4×4 целиком, соседняя прежняя.
            same("биом ячейки", Biome.SNOWY_TAIGA, world.getBiome(c * 16 + 7, 67, 4));
            same("биом рядом", false, world.getBiome(c * 16 + 8, 67, 4).equals(Biome.SNOWY_TAIGA));
        }
        for (int x = -3; x <= 3; x++) {
            for (int y = 62; y <= 68; y++) world.getBlockAt(x, y, 20).setType(Material.STONE, false);
        }

        ArmorStand stand = world.spawn(new Location(world, 0.5, 65, 30.5), ArmorStand.class);
        stand.getEquipment().setHelmet(new ItemStack(Material.DIAMOND_HELMET));
        stand.getEquipment().setItemInMainHand(new ItemStack(Material.STICK, 3));
        stand.setItem(EquipmentSlot.FEET, new ItemStack(Material.IRON_BOOTS));
        same("стойка: шлем", Material.DIAMOND_HELMET, stand.getEquipment().getHelmet().getType());
        same("стойка: рука", new ItemStack(Material.STICK, 3), stand.getEquipment().getItemInMainHand());
        same("стойка: ботинки", Material.IRON_BOOTS, stand.getEquipment().getArmorContents()[0].getType());
        same("стойка: пусто", true, stand.getEquipment().getLeggings().isEmpty());
        same("стойка: шанс", 1f, stand.getEquipment().getHelmetDropChance());
        same("стойка: владелец", stand, stand.getEquipment().getHolder());
        stand.getEquipment().setHelmet(null);
        same("стойка: сняли", true, stand.getEquipment().getItem(EquipmentSlot.HEAD).isEmpty());

        Block air = world.getBlockAt(0, 65, 21);
        ItemFrame frame = world.spawn(air.getLocation(), ItemFrame.class, f -> f.setFacingDirection(BlockFace.SOUTH, true));
        same("рамка: сторона", BlockFace.SOUTH, frame.getFacing());
        same("рамка: без опоры", false, frame.setFacingDirection(BlockFace.EAST, false));
        same("рамка: осталась", BlockFace.SOUTH, frame.getFacing());
        same("рамка: силой", true, frame.setFacingDirection(BlockFace.UP, true));
        same("рамка: вверх", BlockFace.UP, frame.getFacing());
        frame.remove();

        Painting painting = world.spawn(air.getLocation(), Painting.class, p -> p.setFacingDirection(BlockFace.SOUTH, true));
        same("картина: влезает", true, painting.setArt(Art.WASTELAND));
        same("картина: сторона", BlockFace.SOUTH, painting.getFacing());
        same("картина: сюжет", Art.WASTELAND, painting.getArt());
        same("картина: без опоры", false, painting.setFacingDirection(BlockFace.WEST, false));
        same("картина: силой", true, painting.setArt(Art.POINTER, true));
        same("картина: большой сюжет", Art.POINTER, painting.getArt());
        try {
            painting.setFacingDirection(BlockFace.UP, true);
            same("картина: на потолок", "исключение", "ничего");
        } catch (IllegalArgumentException expected) {
            // как в Paper
        }
    }

    private void readBack(World world) {
        int loaded = 0;
        for (int c = 0; c < CHUNKS; c++) loaded += world.isChunkLoaded(c, 0) ? 1 : 0;
        out.accept("decor loaded chunks before reading: " + loaded);
        for (int c = 0; c < CHUNKS; c++) {
            // Чётные чанки поднимает чтение биома, нечётные — чтение блока.
            if (c % 2 == 0) same("биом после выгрузки", Biome.SNOWY_TAIGA, world.getBiome(c * 16 + 5, 65, 6));
            same("блок после выгрузки", Material.GOLD_BLOCK, world.getBlockAt(c * 16 + 5, 64, 5).getType());
            same("биом", Biome.SNOWY_TAIGA, world.getBiome(c * 16 + 5, 65, 6));
        }
    }
}
