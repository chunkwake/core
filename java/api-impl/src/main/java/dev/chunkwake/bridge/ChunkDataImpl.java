package dev.chunkwake.bridge;

import org.bukkit.HeightMap;
import org.bukkit.Material;
import org.bukkit.World;
import org.bukkit.block.Biome;
import org.bukkit.block.data.BlockData;
import org.bukkit.generator.BiomeProvider;
import org.bukkit.generator.ChunkGenerator;
import org.bukkit.generator.WorldInfo;
import org.bukkit.material.MaterialData;

/**
 * {@link ChunkGenerator.ChunkData} для плагинных генераторов: состояния
 * блоков в виде ID из {@code blocks.json} (как у Rust) и сетка 16×16×высота.
 */
final class ChunkDataImpl implements ChunkGenerator.ChunkData {
    final int minY;
    final int maxY;
    final char[] blocks;
    ChunkGeneratorHost.BiomeGridImpl biomeGrid;
    /**
     * Биомы по клеткам 4×4×4 (`x + 4*z + 16*y` от низа чанка), сетевые id
     * {@code Biome.ordinal()}. {@code null} — биомы ещё не заданы (провайдера
     * нет и популятор их не менял), как и раньше в ответе генератора.
     */
    short[] biomes;

    ChunkDataImpl(World world) {
        this(world.getMinHeight(), world.getMaxHeight());
    }

    ChunkDataImpl(int minY, int maxY) {
        this.minY = minY;
        this.maxY = maxY;
        int air = net.minecraft.world.level.block.Block.getId(
                net.minecraft.world.level.block.Blocks.AIR.defaultBlockState());
        if (air < 0 || air > 0xffff) {
            throw new IllegalStateException("chunkwake: id воздуха вне u16: " + air);
        }
        this.blocks = new char[Math.max(0, maxY - minY) * 256];
        java.util.Arrays.fill(this.blocks, (char) air);
    }

    int height() {
        return Math.max(0, maxY - minY);
    }

    static int biomeId(Biome biome) {
        if (biome == null) {
            biome = Biome.PLAINS;
        }
        int id = biome.ordinal();
        return id < 0 ? Biome.PLAINS.ordinal() : id;
    }

    static Biome biomeFromId(int id) {
        Biome[] all = Biome.values();
        return id >= 0 && id < all.length ? all[id] : Biome.PLAINS;
    }

    /** Заполнить сетку биомов из провайдера или legacy {@code BiomeGrid}. */
    void initBiomes(BiomeProvider provider, WorldInfo info, int cx, int cz) {
        if (biomes != null) {
            return;
        }
        int vertical = height() / 4;
        if (vertical <= 0) {
            return;
        }
        if (provider != null) {
            short[] out = new short[vertical * 16];
            int pos = 0;
            for (int yc = 0; yc < vertical; yc++) {
                for (int z4 = 0; z4 < 4; z4++) {
                    for (int x4 = 0; x4 < 4; x4++) {
                        Biome biome = provider.getBiome(info,
                                cx * 16 + x4 * 4,
                                minY + yc * 4,
                                cz * 16 + z4 * 4);
                        out[pos++] = (short) biomeId(biome);
                    }
                }
            }
            biomes = out;
        } else if (biomeGrid != null && biomeGrid.any()) {
            short[] out = new short[vertical * 16];
            int pos = 0;
            for (int yc = 0; yc < vertical; yc++) {
                for (int z4 = 0; z4 < 4; z4++) {
                    for (int x4 = 0; x4 < 4; x4++) {
                        out[pos++] = (short) biomeId(
                                biomeGrid.getBiome(x4 * 4, z4 * 4));
                    }
                }
            }
            biomes = out;
        }
    }

    private void defaultBiomes() {
        if (biomes != null) {
            return;
        }
        int vertical = height() / 4;
        short[] out = new short[Math.max(0, vertical) * 16];
        java.util.Arrays.fill(out, (short) biomeId(Biome.PLAINS));
        biomes = out;
    }

    /** Биом клетки 4×4×4 или {@code null}, если сетка ещё не задана. */
    Biome biomeCell(int qx, int qy, int qz) {
        if (biomes == null || qx < 0 || qx > 3 || qz < 0 || qz > 3) {
            return null;
        }
        int vertical = height() / 4;
        if (qy < 0 || qy >= vertical) {
            return null;
        }
        return biomeFromId(biomes[qy * 16 + qz * 4 + qx] & 0xffff);
    }

    /** Записать биом клетки 4×4×4 (для {@code LimitedRegion.setBiome}). */
    void setBiomeCell(int qx, int qy, int qz, Biome biome) {
        int vertical = height() / 4;
        if (qx < 0 || qx > 3 || qz < 0 || qz > 3 || qy < 0 || qy >= vertical) {
            return;
        }
        defaultBiomes();
        biomes[qy * 16 + qz * 4 + qx] = (short) biomeId(biome);
    }

    int index(int x, int y, int z) {
        if (x < 0 || x >= 16) {
            throw new IllegalArgumentException("x must be between 0 and 15");
        }
        if (z < 0 || z >= 16) {
            throw new IllegalArgumentException("z must be between 0 and 15");
        }
        if (y < minY || y >= maxY) {
            throw new IllegalArgumentException("y (" + y + ") must be between " + minY
                    + " and " + (maxY - 1));
        }
        return (y - minY) * 256 + z * 16 + x;
    }

    void setState(int x, int y, int z, int state) {
        if (state < 0 || state > 0xffff) {
            throw new IllegalArgumentException("chunkwake: id состояния вне u16: " + state);
        }
        blocks[index(x, y, z)] = (char) state;
    }

    @Override public int getMinHeight() { return minY; }

    @Override public int getMaxHeight() { return maxY; }

    @Override public Biome getBiome(int x, int y, int z) {
        if (biomeGrid != null) {
            return biomeGrid.getBiome(x, z);
        }
        return Biome.PLAINS;
    }

    @Override public void setBlock(int x, int y, int z, Material material) {
        if (material == null) {
            material = Material.AIR;
        }
        setBlock(x, y, z, material.createBlockData());
    }

    @Override public void setBlock(int x, int y, int z, MaterialData data) {
        if (data == null) {
            setBlock(x, y, z, Material.AIR);
            return;
        }
        setBlock(x, y, z, data.getItemType());
    }

    @Override public void setBlock(int x, int y, int z, BlockData data) {
        setState(x, y, z, data == null ? 0 : BlockDataImpl.stateId(data));
    }

    @Override public void setRegion(int x1, int y1, int z1, int x2, int y2, int z2, Material material) {
        if (material == null) {
            material = Material.AIR;
        }
        BlockData data = material.createBlockData();
        setRegion(x1, y1, z1, x2, y2, z2, data);
    }

    @Override public void setRegion(int x1, int y1, int z1, int x2, int y2, int z2, MaterialData data) {
        if (data == null) {
            setRegion(x1, y1, z1, x2, y2, z2, Material.AIR);
            return;
        }
        setRegion(x1, y1, z1, x2, y2, z2, data.getItemType());
    }

    @Override public void setRegion(int x1, int y1, int z1, int x2, int y2, int z2, BlockData data) {
        int loX = Math.min(x1, x2);
        int hiX = Math.max(x1, x2);
        int loY = Math.min(y1, y2);
        int hiY = Math.max(y1, y2);
        int loZ = Math.min(z1, z2);
        int hiZ = Math.max(z1, z2);
        int state = data == null ? 0 : BlockDataImpl.stateId(data);
        for (int y = loY; y <= hiY; y++) {
            for (int z = loZ; z <= hiZ; z++) {
                for (int x = loX; x <= hiX; x++) {
                    setState(x, y, z, state);
                }
            }
        }
    }

    @Override public Material getType(int x, int y, int z) {
        return BlockDataImpl.material(blocks[index(x, y, z)]);
    }

    @Override public MaterialData getTypeAndData(int x, int y, int z) {
        return new MaterialData(getType(x, y, z));
    }

    @Override public BlockData getBlockData(int x, int y, int z) {
        return BlockDataImpl.fromId(blocks[index(x, y, z)]);
    }

    @Override public byte getData(int x, int y, int z) {
        return (byte) ChunkSnapshotImpl.legacyData(getBlockData(x, y, z));
    }

    @Override public int getHeight(HeightMap heightMap, int x, int z) {
        if (x < 0 || x >= 16) {
            throw new IllegalArgumentException("x must be between 0 and 15");
        }
        if (z < 0 || z >= 16) {
            throw new IllegalArgumentException("z must be between 0 and 15");
        }
        for (int y = maxY - 1; y >= minY; y--) {
            int state = blocks[index(x, y, z)];
            Material type = BlockDataImpl.material(state);
            if (type != Material.AIR && type != Material.CAVE_AIR && type != Material.VOID_AIR) {
                return y + 1;
            }
        }
        return minY;
    }
}
