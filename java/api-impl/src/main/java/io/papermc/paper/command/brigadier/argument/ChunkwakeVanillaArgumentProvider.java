package io.papermc.paper.command.brigadier.argument;

import dev.chunkwake.bridge.CommandArguments;

/** Провайдер {@link ArgumentTypes}: разбор — в {@link CommandArguments}. */
public final class ChunkwakeVanillaArgumentProvider implements VanillaArgumentProvider {
    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.selector.EntitySelectorArgumentResolver> entity() {
        return CommandArguments.entity();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.selector.PlayerSelectorArgumentResolver> player() {
        return CommandArguments.player();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.selector.EntitySelectorArgumentResolver> entities() {
        return CommandArguments.entities();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.selector.PlayerSelectorArgumentResolver> players() {
        return CommandArguments.players();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.PlayerProfileListResolver> playerProfiles() {
        return CommandArguments.playerProfiles();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.BlockPositionResolver> blockPosition() {
        return CommandArguments.blockPosition();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.ColumnBlockPositionResolver> columnBlockPosition() {
        return CommandArguments.columnBlockPosition();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.FinePositionResolver> finePosition(
            boolean p0) {
        return CommandArguments.finePosition(p0);
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.ColumnFinePositionResolver> columnFinePosition(
            boolean p0) {
        return CommandArguments.columnFinePosition(p0);
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.RotationResolver> rotation() {
        return CommandArguments.rotation();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.resolvers.AngleResolver> angle() {
        return CommandArguments.angle();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.AxisSet> axes() {
        return CommandArguments.axes();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<org.bukkit.block.BlockState> blockState() {
        return CommandArguments.blockState();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.predicate.BlockInWorldPredicate> blockInWorldPredicate() {
        return CommandArguments.blockInWorldPredicate();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<org.bukkit.inventory.ItemStack> itemStack() {
        return CommandArguments.itemStack();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.predicate.ItemStackPredicate> itemStackPredicate() {
        return CommandArguments.itemStackPredicate();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<net.kyori.adventure.text.format.NamedTextColor> namedColor() {
        return CommandArguments.namedColor();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<net.kyori.adventure.text.format.TextColor> hexColor() {
        return CommandArguments.hexColor();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<net.kyori.adventure.text.Component> component() {
        return CommandArguments.component();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<net.kyori.adventure.text.format.Style> style() {
        return CommandArguments.style();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.SignedMessageResolver> signedMessage() {
        return CommandArguments.signedMessage();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<org.bukkit.scoreboard.DisplaySlot> scoreboardDisplaySlot() {
        return CommandArguments.scoreboardDisplaySlot();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<org.bukkit.NamespacedKey> namespacedKey() {
        return CommandArguments.namespacedKey();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<net.kyori.adventure.key.Key> key() {
        return CommandArguments.key();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.range.IntegerRangeProvider> integerRange() {
        return CommandArguments.integerRange();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.command.brigadier.argument.range.DoubleRangeProvider> doubleRange() {
        return CommandArguments.doubleRange();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<org.bukkit.World> world() {
        return CommandArguments.world();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<org.bukkit.GameMode> gameMode() {
        return CommandArguments.gameMode();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<org.bukkit.HeightMap> heightMap() {
        return CommandArguments.heightMap();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<java.util.UUID> uuid() {
        return CommandArguments.uuid();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<org.bukkit.scoreboard.Criteria> objectiveCriteria() {
        return CommandArguments.objectiveCriteria();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.entity.LookAnchor> entityAnchor() {
        return CommandArguments.entityAnchor();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<java.lang.Integer> time(
            int p0) {
        return CommandArguments.time(p0);
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<org.bukkit.block.structure.Mirror> templateMirror() {
        return CommandArguments.templateMirror();
    }

    @Override
    public com.mojang.brigadier.arguments.ArgumentType<org.bukkit.block.structure.StructureRotation> templateRotation() {
        return CommandArguments.templateRotation();
    }

    @Override
    public <T> com.mojang.brigadier.arguments.ArgumentType<io.papermc.paper.registry.TypedKey<T>> resourceKey(
            io.papermc.paper.registry.RegistryKey<T> p0) {
        return CommandArguments.resourceKey(p0);
    }

    @Override
    public <T> com.mojang.brigadier.arguments.ArgumentType<T> resource(
            io.papermc.paper.registry.RegistryKey<T> p0) {
        return CommandArguments.resource(p0);
    }
}
