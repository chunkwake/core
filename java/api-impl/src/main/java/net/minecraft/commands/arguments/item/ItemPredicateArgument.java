package net.minecraft.commands.arguments.item;

import com.mojang.brigadier.StringReader;
import com.mojang.brigadier.arguments.ArgumentType;
import com.mojang.brigadier.context.CommandContext;
import com.mojang.brigadier.exceptions.CommandSyntaxException;
import com.mojang.brigadier.suggestion.Suggestions;
import com.mojang.brigadier.suggestion.SuggestionsBuilder;
import dev.chunkwake.bridge.CommandArguments;
import io.papermc.paper.command.brigadier.argument.predicate.ItemStackPredicate;
import java.util.concurrent.CompletableFuture;
import java.util.function.Predicate;
import net.minecraft.commands.CommandBuildContext;
import net.minecraft.world.item.ItemStack;
import org.bukkit.craftbukkit.inventory.CraftItemStack;

/** NMS {@code ItemPredicateArgument}: предмет, {@code #тег} или {@code *} с условиями. */
public class ItemPredicateArgument implements ArgumentType<ItemPredicateArgument.Result> {
    /** Разобранное условие. */
    public interface Result extends Predicate<ItemStack> {
    }

    public ItemPredicateArgument() {
    }

    public ItemPredicateArgument(CommandBuildContext context) {
    }

    public static ItemPredicateArgument itemPredicate(CommandBuildContext context) {
        return new ItemPredicateArgument(context);
    }

    @Override
    public Result parse(StringReader reader) throws CommandSyntaxException {
        ItemStackPredicate items = CommandArguments.itemStackPredicate().parse(reader);
        return stack -> items.test(CraftItemStack.asBukkitCopy(stack));
    }

    public static <S> Result getItemPredicate(CommandContext<S> context, String name) {
        return context.getArgument(name, Result.class);
    }

    @Override
    public <S> CompletableFuture<Suggestions> listSuggestions(CommandContext<S> context,
            SuggestionsBuilder builder) {
        return CommandArguments.itemStackPredicate().listSuggestions(context, builder);
    }
}
