import java.lang.classfile.ClassFile;
import java.lang.classfile.ClassHierarchyResolver;
import java.lang.classfile.ClassTransform;
import java.lang.classfile.CodeBuilder;
import java.lang.classfile.CodeElement;
import java.lang.classfile.CodeTransform;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.lang.instrument.ClassFileTransformer;
import java.lang.instrument.Instrumentation;
import java.security.ProtectionDomain;
import java.util.function.Consumer;

/**
 * Агент стенда генерации: {@code -javaagent:agent.jar=<каталог>[,features|,blocks]}.
 *
 * <p>Записывает порядок, в котором ваниль декорирует чанки, а с {@code features}
 * ещё и каждый вызов фичи с местом и состоянием случайности; {@code blocks}
 * добавляет к ним каждый поставленный блок (миллионы строк, только для малых миров).
 */
public final class Agent {
    private static final String LEVEL = "net/minecraft/world/level/";
    private static final String PLACE = "(L" + LEVEL + "WorldGenLevel;L" + LEVEL + "chunk/ChunkGenerator;"
            + "Lnet/minecraft/util/RandomSource;Lnet/minecraft/core/BlockPos;)Z";
    private static final String SET = "(Lnet/minecraft/core/BlockPos;L" + LEVEL + "block/state/BlockState;II)Z";
    private static final ClassDesc TRACE = ClassDesc.of("Trace");
    private static final ClassDesc OBJECT = ConstantDescs.CD_Object;

    private Agent() {}

    public static void premain(String args, Instrumentation instrumentation) {
        String[] parts = args.split(",");
        boolean blocks = parts.length > 1 && parts[1].equals("blocks");
        boolean features = blocks || parts.length > 1 && parts[1].equals("features");
        Trace.open(parts[0]);
        instrumentation.addTransformer(new ClassFileTransformer() {
            @Override
            public byte[] transform(ClassLoader loader, String name, Class<?> type, ProtectionDomain domain, byte[] code) {
                if (name == null) {
                    return null;
                }
                if (name.equals(LEVEL + "chunk/ChunkGenerator")) {
                    return patch(loader, code, "applyBiomeDecoration", null, b -> b.aload(1).aload(2)
                            .invokestatic(TRACE, "chunk", MethodTypeDesc.of(ConstantDescs.CD_void, OBJECT, OBJECT)));
                }
                if (blocks && name.equals("net/minecraft/server/level/WorldGenRegion")) {
                    return patch(loader, code, "setBlock", SET, b -> b.aload(1).aload(2)
                            .invokestatic(TRACE, "block", MethodTypeDesc.of(ConstantDescs.CD_void, OBJECT, OBJECT)));
                }
                if (features && name.startsWith(LEVEL + "levelgen/feature/") && name.endsWith("Feature")) {
                    return patch(loader, code, "place", PLACE, b -> b.aload(0).aload(3).aload(4)
                            .invokestatic(TRACE, "place", MethodTypeDesc.of(ConstantDescs.CD_void, OBJECT, OBJECT, OBJECT)));
                }
                return null;
            }
        });
    }

    private static byte[] patch(ClassLoader loader, byte[] code, String method, String type, Consumer<CodeBuilder> prologue) {
        try {
            ClassFile file = ClassFile.of(ClassFile.ClassHierarchyResolverOption.of(ClassHierarchyResolver.ofResourceParsing(loader)));
            CodeTransform start = new CodeTransform() {
                @Override
                public void atStart(CodeBuilder builder) {
                    prologue.accept(builder);
                }

                @Override
                public void accept(CodeBuilder builder, CodeElement element) {
                    builder.with(element);
                }
            };
            return file.transformClass(file.parse(code), ClassTransform.transformingMethodBodies(
                    m -> m.methodName().stringValue().equals(method) && (type == null || m.methodType().stringValue().equals(type)), start));
        } catch (Throwable e) {
            // Без записи порядка сверка бессмысленна: пусть это будет видно.
            Trace.fail(e);
            return null;
        }
    }
}
