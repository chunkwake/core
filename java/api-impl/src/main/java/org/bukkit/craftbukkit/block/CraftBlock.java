package org.bukkit.craftbukkit.block;

import net.minecraft.core.BlockPos;
import net.minecraft.world.level.LevelAccessor;
import org.bukkit.World;
import org.bukkit.block.Block;
import org.bukkit.craftbukkit.CraftWorld;

/** CraftBukkit {@code CraftBlock}: базовый класс каждого блока Bukkit API. */
public class CraftBlock {
    public CraftBlock() {
    }

    public static Block at(World world, BlockPos pos) {
        return world.getBlockAt(pos.getX(), pos.getY(), pos.getZ());
    }

    /** {@code CraftBlock.at(LevelAccessor, BlockPos)} (26.x, CraftEngine). */
    public static Block at(LevelAccessor level, BlockPos pos) {
        return level instanceof net.minecraft.world.level.Level nms && nms.getWorld() instanceof World world
                ? at(world, pos) : null;
    }

    private Block api() {
        return (Block) this;
    }

    public BlockPos getPosition() {
        return new BlockPos(this.api().getX(), this.api().getY(), this.api().getZ());
    }

    public CraftWorld getCraftWorld() {
        return (CraftWorld) this.api().getWorld();
    }

    public LevelAccessor getLevel() {
        return this.getCraftWorld().getHandle();
    }

    /** Состояние блока Minecraft в этой точке мира. */
    public net.minecraft.world.level.block.state.BlockState getNMS() {
        return this.getCraftWorld().getHandle().getBlockState(this.getPosition());
    }
}
