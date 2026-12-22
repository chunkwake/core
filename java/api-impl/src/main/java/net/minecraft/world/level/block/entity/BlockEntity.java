package net.minecraft.world.level.block.entity;

import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.storage.ValueInput;
import net.minecraft.world.level.storage.ValueOutput;

/** Минимальный NMS {@code BlockEntity} (AxiomPaper, NBT-API). */
public class BlockEntity {
    private BlockState blockState = new BlockState(null);

    public BlockState getBlockState() {
        return this.blockState;
    }

    public void setBlockState(BlockState state) {
        this.blockState = state;
    }

    public void saveWithId(ValueOutput output) {
    }

    public void saveWithoutId(ValueOutput output) {
    }

    public void loadWithComponents(ValueInput input) {
    }

    public void load(ValueInput input) {
    }
}
