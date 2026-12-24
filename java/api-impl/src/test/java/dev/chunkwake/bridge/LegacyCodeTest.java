package dev.chunkwake.bridge;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotSame;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static org.objectweb.asm.Opcodes.*;

import java.util.function.Consumer;
import java.util.function.Function;
import org.bukkit.Material;
import org.junit.jupiter.api.Test;
import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Handle;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Type;

/** Код, собранный под старые версии API, после {@link LegacyCode}. */
class LegacyCodeTest {
    /** Класс с одним методом {@code static Object run(Object)}. */
    private static byte[] old(Consumer<MethodVisitor> body) {
        ClassWriter w = new ClassWriter(ClassWriter.COMPUTE_FRAMES | ClassWriter.COMPUTE_MAXS) {
            @Override protected String getCommonSuperClass(String a, String b) { return "java/lang/Object"; }
        };
        w.visit(V1_8, ACC_PUBLIC, "old/Plugin", null, "java/lang/Object", null);
        MethodVisitor m = w.visitMethod(ACC_PUBLIC | ACC_STATIC, "run", "(Ljava/lang/Object;)Ljava/lang/Object;",
                null, null);
        m.visitCode();
        body.accept(m);
        m.visitInsn(ARETURN);
        m.visitMaxs(0, 0);
        m.visitEnd();
        w.visitEnd();
        return w.toByteArray();
    }

    private static Class<?> define(String api, byte[] code) {
        byte[] fixed = new LegacyCode(api).adapt(code);
        return new ClassLoader(LegacyCodeTest.class.getClassLoader()) {
            Class<?> define() { return defineClass("old.Plugin", fixed, 0, fixed.length); }
        }.define();
    }

    private static Object run(String api, Object argument, Consumer<MethodVisitor> body) throws Exception {
        try {
            return define(api, old(body)).getMethod("run", Object.class).invoke(null, argument);
        } catch (java.lang.reflect.InvocationTargetException e) {
            throw new AssertionError(e.getCause());
        }
    }

    private static Object field(String api, String owner, String name) throws Exception {
        return run(api, null, m -> m.visitFieldInsn(GETSTATIC, owner, name, "L" + owner + ";"));
    }

    @Test
    void renamedConstantsResolve() throws Exception {
        assertEquals(org.bukkit.Particle.DUST, field("1.20", "org/bukkit/Particle", "REDSTONE"));
        assertEquals(org.bukkit.entity.EntityType.ITEM, field("1.20", "org/bukkit/entity/EntityType", "DROPPED_ITEM"));
        assertEquals(Material.SHORT_GRASS, field("1.20", "org/bukkit/Material", "GRASS"));
        assertEquals(org.bukkit.scoreboard.DisplaySlot.SIDEBAR_TEAM_RED,
                field("1.20", "org/bukkit/scoreboard/DisplaySlot", "SIDEBAR_RED"));
        assertEquals(Material.STONE, field("1.20", "org/bukkit/Material", "STONE"));
    }

    @Test
    void theSameNameMeansDifferentThingsBeforeParity() {
        String cursor = "org/bukkit/map/MapCursor$Type";
        assertEquals("TARGET_POINT", LegacyNames.rename(LegacyNames.version("1.20"), cursor, "RED_MARKER"));
        assertEquals("RED_MARKER", LegacyNames.rename(LegacyNames.version("1.21"), cursor, "RED_MARKER"));
        assertEquals("RED_MARKER", LegacyNames.rename(LegacyNames.version("1.21"), cursor, "RED_POINTER"));
        assertEquals("MAX_HEALTH", LegacyNames.rename(0, "org/bukkit/attribute/Attribute", "GENERIC_MAX_HEALTH"));
        assertTrue(LegacyNames.version("26.3") > LegacyNames.version("1.21.11"));
        assertTrue(LegacyNames.version("1.9") < LegacyNames.version("1.13"));
    }

    @Test
    void valueOfTakesOldNames() throws Exception {
        assertEquals(org.bukkit.Particle.HAPPY_VILLAGER, run("1.19", null, m -> {
            m.visitLdcInsn("VILLAGER_HAPPY");
            m.visitMethodInsn(INVOKESTATIC, "org/bukkit/Particle", "valueOf",
                    "(Ljava/lang/String;)Lorg/bukkit/Particle;", false);
        }));
        // Ссылка на метод: `EntityType::valueOf`.
        @SuppressWarnings("unchecked")
        var reference = (Function<String, Object>) run("1.19", null, m -> m.visitInvokeDynamicInsn("apply",
                "()Ljava/util/function/Function;",
                new Handle(H_INVOKESTATIC, "java/lang/invoke/LambdaMetafactory", "metafactory",
                        "(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;"
                                + "Ljava/lang/invoke/MethodType;Ljava/lang/invoke/MethodHandle;"
                                + "Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;", false),
                Type.getType("(Ljava/lang/Object;)Ljava/lang/Object;"),
                new Handle(H_INVOKESTATIC, "org/bukkit/entity/EntityType", "valueOf",
                        "(Ljava/lang/String;)Lorg/bukkit/entity/EntityType;", false),
                Type.getType("(Ljava/lang/String;)Lorg/bukkit/entity/EntityType;")));
        assertEquals(org.bukkit.entity.EntityType.TNT, reference.apply("PRIMED_TNT"));
    }

    @Test
    void classesThatBecameInterfacesAreCalledAsInterfaces() throws Exception {
        var view = (org.bukkit.inventory.InventoryView) java.lang.reflect.Proxy.newProxyInstance(
                LegacyCodeTest.class.getClassLoader(), new Class<?>[] {org.bukkit.inventory.InventoryView.class},
                (p, method, a) -> method.getName().equals("getTitle") ? "Chest" : null);
        assertEquals("Chest", run("1.20", view, m -> {
            m.visitVarInsn(ALOAD, 0);
            m.visitTypeInsn(CHECKCAST, "org/bukkit/inventory/InventoryView");
            m.visitMethodInsn(INVOKEVIRTUAL, "org/bukkit/inventory/InventoryView", "getTitle",
                    "()Ljava/lang/String;", false);
        }));
    }

    @Test
    void movedTypesAreRenamedEverywhere() {
        byte[] code = old(m -> {
            m.visitVarInsn(ALOAD, 0);
            m.visitTypeInsn(CHECKCAST, "org/bukkit/entity/Cow");
            m.visitTypeInsn(CHECKCAST, "[Lorg/bukkit/entity/Slime;");
            m.visitLdcInsn("Cow org/bukkit/entity/Cow is text");
            m.visitInsn(POP);
        });
        String before = String.join(" ", types(new LegacyCode("1.21.4").adapt(code)));
        assertTrue(before.contains("org/bukkit/entity/AbstractCow"), before);
        assertTrue(before.contains("[Lorg/bukkit/entity/AbstractCubeMob;"), before);
        String after = String.join(" ", types(new LegacyCode("26.3").adapt(code)));
        assertFalse(after.contains("Abstract"), after);
    }

    private static java.util.List<String> types(byte[] code) {
        var out = new java.util.ArrayList<String>();
        new ClassReader(code).accept(new ClassVisitor(ASM9) {
            @Override public MethodVisitor visitMethod(int a, String n, String d, String s, String[] e) {
                return new MethodVisitor(ASM9) {
                    @Override public void visitTypeInsn(int opcode, String type) { out.add(type); }
                };
            }
        }, 0);
        return out;
    }

    @Test
    void modernPluginsDoNotSeeLegacyMaterials() throws Exception {
        Consumer<MethodVisitor> values = m -> m.visitMethodInsn(INVOKESTATIC, "org/bukkit/Material", "values",
                "()[Lorg/bukkit/Material;", false);
        for (Material m : (Material[]) run("1.21", null, values)) {
            assertFalse(m.isLegacy());
        }
        assertEquals(Material.LEGACY_AIR, ((Material[]) run(null, null, values))[0]);
        assertEquals(Material.LEGACY_WOOL, field(null, "org/bukkit/Material", "WOOL"));
    }

    @Test
    void untouchedClassesKeepTheirBytes() {
        byte[] plain = old(m -> m.visitInsn(ACONST_NULL));
        assertSame(plain, new LegacyCode("1.20").adapt(plain));
        byte[] other = old(m -> m.visitFieldInsn(GETSTATIC, "org/bukkit/GameMode", "CREATIVE",
                "Lorg/bukkit/GameMode;"));
        assertSame(other, new LegacyCode("1.20").adapt(other));
        byte[] sound = old(m -> m.visitFieldInsn(GETSTATIC, "org/bukkit/Sound", "BLOCK_ANVIL_LAND",
                "Lorg/bukkit/Sound;"));
        assertNotSame(sound, new LegacyCode("1.20").adapt(sound));
    }
}
