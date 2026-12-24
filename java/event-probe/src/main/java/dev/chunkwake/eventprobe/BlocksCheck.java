package dev.chunkwake.eventprobe;

import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.block.data.BlockData;
import org.bukkit.block.data.Levelled;
import org.bukkit.block.data.MultipleFacing;
import org.bukkit.block.data.Waterlogged;
import org.bukkit.entity.FallingBlock;
import org.bukkit.entity.Item;

/** Опоры, падение и реакция блоков на соседей: ставим, ломаем опору, сверяем. */
final class BlocksCheck {
    /** Приёмник сверки: что, ждали, получили. */
    interface Same {
        void check(String what, Object want, Object got);
    }

    private static final int Y = 120;
    private final World world;
    private final Same same;

    BlocksCheck(World world, Same same) {
        this.world = world;
        this.same = same;
    }

    private Block at(int x, int y, int z) {
        return world.getBlockAt(x, Y + y, z);
    }

    private void set(int x, int y, int z, String data) {
        at(x, y, z).setBlockData(org.bukkit.Bukkit.createBlockData("minecraft:" + data));
    }

    private void type(String what, Material want, Block got) {
        same.check(what, want, got.getType());
    }

    private long items(int x, int y, int z, Material type) {
        return world.getNearbyEntities(new Location(world, x + 0.5, Y + y + 0.5, z + 0.5), 1.5, 2.5, 1.5)
                .stream().filter(e -> e instanceof Item i && i.getItemStack().getType() == type)
                .mapToInt(e -> ((Item) e).getItemStack().getAmount()).sum();
    }

    void start() {
        for (int x = -2; x < 14; x++) {
            for (int z = -14; z < 1; z++) {
                at(x, 0, z).setType(Material.STONE);
            }
        }
        // Факел на полу и на стене.
        set(0, 1, 0, "dirt");
        set(0, 2, 0, "torch");
        set(-1, 1, 0, "wall_torch[facing=west]");
        at(0, 1, 0).setType(Material.AIR);
        type("факел без пола", Material.AIR, at(0, 2, 0));
        type("факел без стены", Material.AIR, at(-1, 1, 0));
        same.check("факелы выпали", 2L, items(0, 1, 0, Material.TORCH));

        // Дверь плагины ставят половинами: первая ждёт вторую.
        set(3, 1, 0, "oak_door[half=lower,facing=north]");
        type("нижняя половина двери ждёт верхнюю", Material.OAK_DOOR, at(3, 1, 0));
        set(3, 2, 0, "oak_door[half=upper,facing=north]");
        type("дверь стоит", Material.OAK_DOOR, at(3, 1, 0));
        at(3, 0, 0).setType(Material.AIR);
        type("дверь без пола, низ", Material.AIR, at(3, 1, 0));
        type("дверь без пола, верх", Material.AIR, at(3, 2, 0));
        same.check("дверь выпала одна", 1L, items(3, 1, 0, Material.OAK_DOOR));
        at(3, 0, 0).setType(Material.STONE);

        // Без физики блок остаётся висеть.
        at(6, 5, 0).setType(Material.TORCH, false);
        type("факел без физики", Material.TORCH, at(6, 5, 0));

        // Заводнённый факел-коралл и лестница оставляют воду.
        set(6, 1, 0, "dirt");
        set(6, 1, -1, "ladder[facing=north,waterlogged=true]");
        at(6, 1, 0).setType(Material.AIR);
        type("вода на месте лестницы", Material.WATER, at(6, 1, -1));
        at(6, 1, -1).setType(Material.AIR);

        // Лиана теряет только грань без опоры.
        set(9, 1, 0, "stone");
        set(10, 1, 1, "stone");
        set(10, 1, 0, "vine[west=true,south=true]");
        at(9, 1, 0).setType(Material.AIR);
        if (at(10, 1, 0).getBlockData() instanceof MultipleFacing v) {
            same.check("грань лианы без опоры", "[SOUTH]", v.getFaces().toString());
        } else {
            type("лиана осталась", Material.VINE, at(10, 1, 0));
        }
        at(10, 1, 0).setType(Material.AIR);
        at(10, 1, 1).setType(Material.AIR);

        // Забор соединяется с соседом, поставленным плагином.
        set(12, 1, 0, "oak_fence");
        set(13, 1, 0, "oak_fence");
        same.check("заборы соединились", true,
                at(12, 1, 0).getBlockData().getAsString().contains("east=true"));

        // Падение: песок до пола, наковальня на факел — предметом.
        set(0, 6, -4, "sand");
        set(3, 1, -4, "torch");
        set(3, 6, -4, "gravel");
        FallingBlock fb = world.spawnFallingBlock(new Location(world, 6.5, Y + 5, -3.5),
                org.bukkit.Bukkit.createBlockData("minecraft:oak_log[axis=x]"));
        same.check("состояние падающего блока", "minecraft:oak_log[axis=x]", fb.getBlockData().getAsString());
        fb.setDropItem(false);
        same.check("DropItem", false, fb.getDropItem());

        // Тростник осыпается снизу вверх, стебель за стеблем.
        set(9, 0, -4, "dirt");
        set(10, 0, -4, "water");
        for (int y = 1; y < 4; y++) {
            set(9, y, -4, "sugar_cane");
        }

        // Цементный порошок у воды, коралл без воды, тропинка под камнем.
        set(12, 1, -4, "stone");
        BlockData slab = org.bukkit.Bukkit.createBlockData("minecraft:oak_stairs[waterlogged=true]");
        same.check("ступень заводнена", true, ((Waterlogged) slab).isWaterlogged());
        set(0, 0, -8, "water");
        set(1, 0, -8, "red_concrete_powder");
        type("порошок затвердел", Material.RED_CONCRETE, at(1, 0, -8));
        set(3, 0, -8, "dirt_path");
        set(3, 1, -8, "stone");

        // Губка впитывает воду рядом.
        set(6, 0, -8, "water");
        set(6, 1, -8, "sponge");
        type("губка впитала", Material.WET_SPONGE, at(6, 1, -8));
        type("вода ушла", Material.AIR, at(6, 0, -8));

        // Снег сверху белит траву, свеча и компостер — обычные состояния.
        set(9, 0, -8, "grass_block");
        set(9, 1, -8, "snow");
        same.check("трава под снегом", true, at(9, 0, -8).getBlockData().getAsString().contains("snowy=true"));
        set(12, 0, -8, "composter[level=3]");
        same.check("компостер", 3, ((Levelled) at(12, 0, -8).getBlockData()).getLevel());

        // Сталактит падает целиком, сталагмит ломается.
        set(0, 6, -12, "stone");
        set(0, 5, -12, "pointed_dripstone[vertical_direction=down]".replace("vertical_direction",
                tipKey()));
        set(0, 4, -12, "pointed_dripstone[" + tipKey() + "=down]");
        same.check("основание сталактита", true,
                at(0, 5, -12).getBlockData().getAsString().contains("thickness=frustum"));
        at(0, 6, -12).setType(Material.AIR);
        set(3, 1, -12, "pointed_dripstone[" + tipKey() + "=up]");
        at(3, 0, -12).setType(Material.AIR);

        at(9, 1, -4).setType(Material.AIR);
    }

    /** Имя свойства кончика: в 26.3 — {@code tip_direction}. */
    private static String tipKey() {
        String all = Material.POINTED_DRIPSTONE.createBlockData().getAsString();
        return all.contains("tip_direction") ? "tip_direction" : "vertical_direction";
    }

    void later() {
        type("песок ушёл", Material.AIR, at(0, 6, -4));
        type("песок упал", Material.SAND, at(0, 1, -4));
        type("факел под гравием цел", Material.TORCH, at(3, 1, -4));
        same.check("гравий выпал предметом", 1L, items(3, 1, -4, Material.GRAVEL));
        same.check("бревно легло", "minecraft:oak_log[axis=x]", at(6, 1, -4).getBlockData().getAsString());
        for (int y = 1; y < 4; y++) {
            type("тростник " + y, Material.AIR, at(9, y, -4));
        }
        type("тропинка стала землёй", Material.DIRT, at(3, 0, -8));
        type("сталактит упал", Material.AIR, at(0, 5, -12));
        type("кончик упал", Material.AIR, at(0, 4, -12));
        type("сталагмит без пола", Material.AIR, at(3, 1, -12));
        same.check("падающих блоков не осталось", 0, world.getEntitiesByClass(FallingBlock.class).size());
    }
}
