package io.papermc.paper.datacomponent.item.blocksattacks;

import dev.chunkwake.bridge.ItemComponents2;

/** Провайдер частей компонента {@code blocks_attacks}. */
public final class ChunkwakeBlocksAttacksBridge implements BlocksAttacksBridge {
    @Override public DamageReduction.Builder blocksAttacksDamageReduction() {
        return ItemComponents2.damageReduction();
    }

    @Override public ItemDamageFunction.Builder blocksAttacksItemDamageFunction() {
        return ItemComponents2.itemDamageFunction();
    }
}
