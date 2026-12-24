// Генератор таблицы `api-impl/src/main/resources/chunkwake/block-types.txt`:
// свойства `BlockType`, которых нет в данных генератора игры. Строка —
// `блок флаги горючесть трение инструмент`; флаги: 1 — реагирует на нажатие
// (`CraftBlockType.isInteractable`), 2 — падает (`Fallable`). Запускается
// руками при смене версии игры.
//
//   java -cp <server.jar;libraries/*> GenBlockTypes.java <выход>
import java.lang.reflect.Method;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.Fallable;
import net.minecraft.world.level.block.FireBlock;
import net.minecraft.world.level.block.state.BlockBehaviour;

public final class GenBlockTypes {
    private static boolean interactable(Block block) {
        for (Class<?> c = block.getClass(); c != null && c != BlockBehaviour.class; c = c.getSuperclass()) {
            for (Method m : c.getDeclaredMethods()) {
                if (m.getName().equals("useWithoutItem") || m.getName().equals("useItemOn")) {
                    return true;
                }
            }
        }
        return false;
    }

    public static void main(String[] args) throws Exception {
        net.minecraft.SharedConstants.tryDetectVersion();
        net.minecraft.server.Bootstrap.bootStrap();
        var odds = FireBlock.class.getDeclaredField("igniteOdds");
        odds.setAccessible(true);
        Map<?, ?> ignite = (Map<?, ?>) odds.get(Blocks.FIRE);
        List<String> out = new ArrayList<>();
        for (Block block : BuiltInRegistries.BLOCK) {
            int flags = (interactable(block) ? 1 : 0) | (block instanceof Fallable ? 2 : 0);
            Object burn = ignite.get(block);
            out.add(BuiltInRegistries.BLOCK.getKey(block).getPath() + " " + flags + " " + (burn == null ? 0 : burn)
                    + " " + block.getFriction() + " "
                    + block.defaultBlockState().instrument().getSerializedName());
        }
        Files.write(Path.of(args[0]), out);
        System.exit(0);
    }
}
