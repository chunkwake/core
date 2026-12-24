package net.minecraft.commands.arguments.blocks;

import com.mojang.brigadier.StringReader;
import com.mojang.brigadier.arguments.ArgumentType;
import com.mojang.brigadier.context.CommandContext;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import com.mojang.brigadier.suggestion.Suggestions;
import com.mojang.brigadier.suggestion.SuggestionsBuilder;
import dev.chunkwake.bridge.CommandArguments;
import java.util.concurrent.CompletableFuture;
import java.util.function.Predicate;
import net.minecraft.commands.CommandBuildContext;
import net.minecraft.world.level.block.state.pattern.BlockInWorld;
import org.bukkit.block.data.BlockData;

/** NMS {@code BlockPredicateArgument}: блок или {@code #тег}, можно со свойствами. */
public class BlockPredicateArgument implements ArgumentType<BlockPredicateArgument.Result> {
    /** Разобранное условие. */
    public interface Result extends Predicate<BlockInWorld> {
        boolean requiresNbt();
    }

    private record Match(Predicate<BlockData> blocks) implements Result {
        @Override
        public boolean test(BlockInWorld block) {
            return this.blocks.test(org.bukkit.Bukkit.createBlockData(block.getState().toString()));
        }

        @Override
        public boolean requiresNbt() {
            return false;
        }
    }

    public BlockPredicateArgument() {
    }

    public BlockPredicateArgument(CommandBuildContext context) {
    }

    public static BlockPredicateArgument blockPredicate(CommandBuildContext context) {
        return new BlockPredicateArgument(context);
    }

    @Override
    public Result parse(StringReader reader) throws CommandSyntaxException {
        return new Match(CommandArguments.blockPredicate(reader));
    }

    public static <S> Predicate<BlockInWorld> getBlockPredicate(CommandContext<S> context, String name) {
        return context.getArgument(name, Result.class);
    }

    @Override
    public <S> CompletableFuture<Suggestions> listSuggestions(CommandContext<S> context,
            SuggestionsBuilder builder) {
        return CommandArguments.blockInWorldPredicate().listSuggestions(context, builder);
    }
}
