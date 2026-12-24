package dev.chunkwake.bridge;

import static java.lang.constant.ConstantDescs.CD_Object;
import static java.lang.constant.ConstantDescs.CD_boolean;
import static java.lang.constant.ConstantDescs.CD_int;
import static java.lang.constant.ConstantDescs.CD_void;

import java.lang.classfile.ClassFile;
import java.lang.classfile.CodeBuilder;
import java.lang.classfile.TypeKind;
import java.lang.constant.ClassDesc;
import java.lang.constant.MethodTypeDesc;
import java.lang.invoke.MethodHandles;
import java.lang.reflect.AccessFlag;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Классы-обёртки «интерфейс Bukkit → делегат», собранные во время работы.
 *
 * <p>Раньше каждый вызов API плагина шёл через {@code java.lang.reflect.Proxy}:
 * массив аргументов, поиск метода по хеш-таблице, {@code Method.invoke}. Здесь
 * на каждую пару (набор интерфейсов, класс делегата) один раз создаётся
 * обычный класс, в котором метод интерфейса — прямой вызов публичного метода
 * делегата; JIT встраивает его целиком.
 *
 * <p>Правила те же, что были у прокси (см. {@link Stub}): сначала метод
 * делегата, затем default-метод интерфейса, затем мягкое значение. Default
 * наследуется от интерфейса сам, если правило Java однозначно; иначе вызов
 * идёт медленным путём {@link Stub#missing}.
 *
 * <p>Среди «интерфейсов» может быть один класс CraftBukkit ({@code CraftMob}):
 * он становится предком обёртки, а его публичные методы, которые умеет
 * делегат, переопределяются.
 */
final class StubClasses {
    /** Общий вид сгенерированных классов: делегат и изготовитель новых обёрток. */
    interface Wrapper {
        /** Делегат обёртки. */
        Object chunkwake$impl();

        /** Объект, от имени которого зовутся default-методы (обычно сама обёртка). */
        Object chunkwake$self();

        /** Новая обёртка того же класса; {@code self == null} — сама обёртка. */
        Object chunkwake$new(Object impl, Object self);
    }

    private static final ClassDesc CD_WRAPPER = desc(Wrapper.class);
    private static final ClassDesc CD_STUB = desc(Stub.class);
    private static final ClassDesc CD_CHAINED = desc(Stub.Chained.class);
    private static final ClassDesc CD_METHODS = ClassDesc.of("java.lang.reflect.Method").arrayType();
    private static final ClassDesc CD_METHOD = ClassDesc.of("java.lang.reflect.Method");
    private static final MethodTypeDesc MTD_INIT = MethodTypeDesc.of(CD_void, CD_Object, CD_Object);
    private static final AtomicInteger NEXT = new AtomicInteger();

    /** Одна сгенерированная обёртка набора интерфейсов над классом делегата. */
    private record Entry(Class<?>[] ifaces, boolean outer, Wrapper prototype) {
    }

    /** Обёртки по классу делегата: список короткий, ищем перебором без хеша. */
    private static final ClassValue<Shapes> SHAPES = new ClassValue<>() {
        @Override
        protected Shapes computeValue(Class<?> type) {
            return new Shapes();
        }
    };

    private static final class Shapes {
        volatile Entry[] entries = new Entry[0];
    }

    private StubClasses() {
    }

    /**
     * Обёртка {@code impl} под интерфейсы {@code ifaces} или {@code null}, если
     * класс собрать нельзя (делегат-лямбда, чужой загрузчик, закрытый тип):
     * вызывающий вернётся к {@code Proxy}.
     *
     * @param self от чьего имени звать default-методы; {@code null} — от обёртки
     */
    static Object wrap(Class<?>[] ifaces, Object impl, Object self) {
        Shapes shapes = SHAPES.get(impl.getClass());
        boolean outer = self != null;
        Entry entry = find(shapes.entries, ifaces, outer);
        if (entry == null) {
            entry = define(shapes, ifaces, impl.getClass(), links(ifaces, impl), outer);
        }
        return entry.prototype == null ? null : entry.prototype.chunkwake$new(impl, self);
    }

    /** Собирается ли обёртка (для тестов: делегат создавать не нужно). */
    static boolean buildable(Class<?>[] ifaces, Class<?> impl) {
        return define(SHAPES.get(impl), ifaces, impl, new Class<?>[] {impl}, true).prototype != null;
    }

    /**
     * Где искать методы: у обычного делегата — он сам, у сущности — вся цепочка
     * {@link Stub.Chained} (виды → impl → общие). Состав цепочки зависит только
     * от интерфейсов, поэтому её классы запоминаются вместе с обёрткой.
     */
    private static Class<?>[] links(Class<?>[] ifaces, Object impl) {
        if (impl instanceof Stub.Chained chained && Stub.entity(ifaces)) {
            return Arrays.stream(chained.chain()).map(Object::getClass).toArray(Class<?>[]::new);
        }
        return new Class<?>[] {impl.getClass()};
    }

    private static Entry find(Entry[] entries, Class<?>[] ifaces, boolean outer) {
        next:
        for (Entry e : entries) {
            if (e.outer != outer || e.ifaces.length != ifaces.length) {
                continue;
            }
            for (int i = 0; i < ifaces.length; i++) {
                if (e.ifaces[i] != ifaces[i]) {
                    continue next;
                }
            }
            return e;
        }
        return null;
    }

    private static Entry define(Shapes shapes, Class<?>[] ifaces, Class<?> impl, Class<?>[] links,
            boolean outer) {
        synchronized (shapes) {
            Entry entry = find(shapes.entries, ifaces, outer);
            if (entry != null) {
                return entry;
            }
            Wrapper prototype = null;
            if (supported(ifaces, impl) && Arrays.stream(links)
                    .allMatch(link -> reachable(link, StubClasses.class.getClassLoader()))) {
                try {
                    prototype = build(ifaces, impl, links, outer);
                } catch (ReflectiveOperationException | LinkageError | RuntimeException e) {
                    Bridge.log(2, "stub: " + ifaces[ifaces.length - 1].getSimpleName() + " over "
                            + impl.getName() + " stays a proxy: " + e);
                }
            }
            entry = new Entry(ifaces.clone(), outer, prototype);
            Entry[] grown = Arrays.copyOf(shapes.entries, shapes.entries.length + 1);
            grown[grown.length - 1] = entry;
            shapes.entries = grown;
            return entry;
        }
    }

    private static boolean supported(Class<?>[] ifaces, Class<?> impl) {
        ClassLoader loader = StubClasses.class.getClassLoader();
        if (impl.isHidden() || !reachable(impl, loader)) {
            return false;
        }
        for (Class<?> iface : ifaces) {
            if (!iface.isInterface() && Modifier.isFinal(iface.getModifiers()) || iface.isHidden() || iface.isSealed() || !reachable(iface, loader)) {
                return false;
            }
        }
        return true;
    }

    /** Виден ли класс по имени из нашего загрузчика и пакета. */
    private static boolean reachable(Class<?> type, ClassLoader loader) {
        if (!Modifier.isPublic(type.getModifiers()) || nestedClosed(type)) {
            if (type.getClassLoader() != loader || !type.getPackageName().equals(StubClasses.class.getPackageName())) {
                return false;
            }
        }
        try {
            return Class.forName(type.getName(), false, loader) == type;
        } catch (ClassNotFoundException | LinkageError e) {
            return false;
        }
    }

    /** Вложенный protected/private класс: у JVM права другие, чем у Java. */
    private static boolean nestedClosed(Class<?> type) {
        return type.isMemberClass() && !Modifier.isPublic(type.getModifiers());
    }

    private static ClassDesc desc(Class<?> type) {
        return ClassDesc.ofDescriptor(type.descriptorString());
    }

    private static MethodTypeDesc typeDesc(Method m) {
        ClassDesc[] params = new ClassDesc[m.getParameterCount()];
        Class<?>[] types = m.getParameterTypes();
        for (int i = 0; i < params.length; i++) {
            params[i] = desc(types[i]);
        }
        return MethodTypeDesc.of(desc(m.getReturnType()), params);
    }

    private static Wrapper build(Class<?>[] ifaces, Class<?> impl, Class<?>[] links, boolean outer)
            throws ReflectiveOperationException {
        Class<?> last = ifaces[ifaces.length - 1];
        ClassDesc me = ClassDesc.of(StubClasses.class.getPackageName(),
                "Api$" + last.getSimpleName() + "$" + NEXT.incrementAndGet());
        Map<String, List<Method>> bySignature = new LinkedHashMap<>();
        Class<?> parent = Arrays.stream(ifaces).filter(c -> !c.isInterface()).findFirst().orElse(Object.class);
        for (Class<?> iface : ifaces) {
            for (Method m : iface.getMethods()) {
                if (!Modifier.isStatic(m.getModifiers()) && !Modifier.isFinal(m.getModifiers()) && !objectMethod(m)) {
                    bySignature.computeIfAbsent(m.getName() + typeDesc(m).descriptorString(),
                            k -> new ArrayList<>(1)).add(m);
                }
            }
        }
        List<Method> slow = new ArrayList<>();
        byte[] bytes = ClassFile.of(ClassFile.StackMapsOption.GENERATE_STACK_MAPS).build(me, cb -> {
            cb.withFlags(AccessFlag.FINAL, AccessFlag.SUPER, AccessFlag.SYNTHETIC);
            java.util.Set<ClassDesc> all = new java.util.LinkedHashSet<>();
            for (Class<?> iface : ifaces) {
                if (iface.isInterface()) {
                    all.add(desc(iface));
                }
            }
            all.add(CD_WRAPPER);
            cb.withSuperclass(desc(parent));
            cb.withInterfaceSymbols(all.toArray(ClassDesc[]::new));
            ClassDesc delegate = desc(impl);
            cb.withField("impl", delegate, ClassFile.ACC_PRIVATE | ClassFile.ACC_FINAL);
            cb.withField("self", CD_Object, ClassFile.ACC_PRIVATE | ClassFile.ACC_FINAL);
            cb.withField("METHODS", CD_METHODS, ClassFile.ACC_STATIC);
            service(cb, me, delegate, desc(parent));
            for (List<Method> group : bySignature.values()) {
                Method m = group.get(0);
                Method target = null;
                int link = 0;
                for (; link < links.length; link++) {
                    target = Stub.find(links[link], m).orElse(null);
                    // Одно имя у видов значит разное (`getColor`): тип тоже должен подойти.
                    // Своё у предка (`getHandle`) уже обещано: хватит приведения типа.
                    if (target != null && (links.length == 1 || !m.getDeclaringClass().isInterface()
                            || Stub.returns(target, m))) {
                        break;
                    }
                    target = null;
                }
                if (target != null && convertible(target.getReturnType(), m.getReturnType())
                        && acceptable(target)) {
                    direct(cb, me, delegate, links[link] == impl ? -1 : link, links[Math.min(link, links.length - 1)],
                            m, target);
                } else if (target == null && group.stream().anyMatch(k -> !k.getDeclaringClass().isInterface())) {
                    // метод уже написан в предке
                    continue;
                } else if (target == null && !outer && inheritsDefault(group)) {
                    // default-метод интерфейса унаследуется сам
                    continue;
                } else {
                    Method chosen = group.stream().filter(Method::isDefault).findFirst().orElse(m);
                    slowPath(cb, me, chosen, slow.size());
                    slow.add(chosen);
                }
            }
        });
        MethodHandles.Lookup lookup = MethodHandles.lookup();
        Class<?> type = lookup.defineClass(bytes);
        lookup.findStaticVarHandle(type, "METHODS", Method[].class).set(slow.toArray(Method[]::new));
        // Прототип держит пустые поля и служит только изготовителем.
        java.lang.reflect.Constructor<?> make = type.getDeclaredConstructor(Object.class, Object.class);
        return (Wrapper) make.newInstance(null, null);
    }

    /** Методы Object, которые обслуживаем сами ({@code equals/hashCode/toString}). */
    private static boolean objectMethod(Method m) {
        return switch (m.getName()) {
            case "equals" -> m.getParameterCount() == 1 && m.getParameterTypes()[0] == Object.class;
            case "hashCode", "toString" -> m.getParameterCount() == 0;
            default -> false;
        };
    }

    /** Один default без соперников: JVM выберет его однозначно. */
    private static boolean inheritsDefault(List<Method> group) {
        Method first = group.get(0);
        if (!first.isDefault()) {
            return false;
        }
        for (Method m : group) {
            if (m.getDeclaringClass() != first.getDeclaringClass()) {
                return false;
            }
        }
        return true;
    }

    /** Типы метода делегата должны быть видны обёртке (она в пакете моста). */
    private static boolean acceptable(Method target) {
        return Modifier.isPublic(target.getModifiers()) && !Modifier.isStatic(target.getModifiers());
    }

    /**
     * Можно ли вернуть результат делегата прямо: ссылка — через checkcast,
     * примитив — только свой. Остальное решает медленный путь с упаковкой.
     */
    private static boolean convertible(Class<?> from, Class<?> to) {
        if (to == void.class) {
            return true;
        }
        if (from.isPrimitive() || to.isPrimitive()) {
            return from == to;
        }
        // Несовместимые классы: checkcast упал бы всегда.
        return to.isInterface() || from.isInterface() || to.isAssignableFrom(from) || from.isAssignableFrom(to);
    }

    private static void service(java.lang.classfile.ClassBuilder cb, ClassDesc me, ClassDesc delegate,
            ClassDesc parent) {
        cb.withMethodBody("<init>", MTD_INIT, 0, code -> {
            code.aload(0).invokespecial(parent, "<init>", MethodTypeDesc.of(CD_void));
            code.aload(0).aload(1).checkcast(delegate).putfield(me, "impl", delegate);
            code.aload(2).ifThenElse(java.lang.classfile.Opcode.IFNULL,
                    own -> own.aload(0).aload(0).putfield(me, "self", CD_Object),
                    given -> given.aload(0).aload(2).putfield(me, "self", CD_Object));
            code.return_();
        });
        cb.withMethodBody("chunkwake$impl", MethodTypeDesc.of(CD_Object), ClassFile.ACC_PUBLIC,
                code -> code.aload(0).getfield(me, "impl", delegate).areturn());
        cb.withMethodBody("chunkwake$self", MethodTypeDesc.of(CD_Object), ClassFile.ACC_PUBLIC,
                code -> code.aload(0).getfield(me, "self", CD_Object).areturn());
        cb.withMethodBody("chunkwake$new", MethodTypeDesc.of(CD_Object, CD_Object, CD_Object),
                ClassFile.ACC_PUBLIC, code -> code.new_(me).dup().aload(1).aload(2)
                        .invokespecial(me, "<init>", MTD_INIT).areturn());
        cb.withMethodBody("equals", MethodTypeDesc.of(CD_boolean, CD_Object), ClassFile.ACC_PUBLIC,
                code -> code.aload(0).aload(1)
                        .invokestatic(CD_STUB, "same", MethodTypeDesc.of(CD_boolean, CD_Object, CD_Object))
                        .ireturn());
        cb.withMethodBody("hashCode", MethodTypeDesc.of(CD_int), ClassFile.ACC_PUBLIC,
                code -> code.aload(0).getfield(me, "impl", delegate)
                        .invokevirtual(CD_Object, "hashCode", MethodTypeDesc.of(CD_int)).ireturn());
        cb.withMethodBody("toString", MethodTypeDesc.of(java.lang.constant.ConstantDescs.CD_String),
                ClassFile.ACC_PUBLIC, code -> code.aload(0).getfield(me, "impl", delegate)
                        .invokevirtual(CD_Object, "toString",
                                MethodTypeDesc.of(java.lang.constant.ConstantDescs.CD_String)).areturn());
    }

    /** Прямой вызов метода делегата или звена {@code link} его цепочки (-1 — сам делегат). */
    private static void direct(java.lang.classfile.ClassBuilder cb, ClassDesc me, ClassDesc delegate,
            int link, Class<?> owner, Method m, Method target) {
        cb.withMethodBody(m.getName(), typeDesc(m), ClassFile.ACC_PUBLIC, code -> {
            code.aload(0).getfield(me, "impl", delegate);
            if (link >= 0) {
                code.invokeinterface(CD_CHAINED, "chain", MethodTypeDesc.of(CD_Object.arrayType()))
                        .loadConstant(link).aaload().checkcast(desc(owner));
            }
            Class<?>[] types = m.getParameterTypes();
            for (int i = 0; i < types.length; i++) {
                code.loadLocal(TypeKind.from(types[i]), code.parameterSlot(i));
            }
            code.invokevirtual(desc(owner), target.getName(), typeDesc(target));
            Class<?> from = target.getReturnType();
            Class<?> to = m.getReturnType();
            if (to == void.class) {
                if (from == long.class || from == double.class) {
                    code.pop2();
                } else if (from != void.class) {
                    code.pop();
                }
                code.return_();
                return;
            }
            if (!to.isAssignableFrom(from)) {
                code.checkcast(desc(to));
            }
            code.return_(TypeKind.from(to));
        });
    }

    /** Нет подходящего метода: упаковать аргументы и отдать {@link Stub#missing}. */
    private static void slowPath(java.lang.classfile.ClassBuilder cb, ClassDesc me, Method m, int index) {
        cb.withMethodBody(m.getName(), typeDesc(m), ClassFile.ACC_PUBLIC, code -> {
            code.aload(0).invokevirtual(me, "chunkwake$impl", MethodTypeDesc.of(CD_Object));
            code.aload(0).getfield(me, "self", CD_Object);
            code.getstatic(me, "METHODS", CD_METHODS).loadConstant(index).aaload();
            Class<?>[] types = m.getParameterTypes();
            code.loadConstant(types.length).anewarray(CD_Object);
            for (int i = 0; i < types.length; i++) {
                code.dup().loadConstant(i);
                code.loadLocal(TypeKind.from(types[i]), code.parameterSlot(i));
                if (types[i].isPrimitive()) {
                    ClassDesc box = desc(boxed(types[i]));
                    code.invokestatic(box, "valueOf", MethodTypeDesc.of(box, desc(types[i])));
                }
                code.aastore();
            }
            code.invokestatic(CD_STUB, "missing",
                    MethodTypeDesc.of(CD_Object, CD_Object, CD_Object, CD_METHOD, CD_Object.arrayType()));
            Class<?> to = m.getReturnType();
            if (to == void.class) {
                code.pop().return_();
            } else if (to.isPrimitive()) {
                ClassDesc box = desc(boxed(to));
                code.checkcast(box).invokevirtual(box, to.getName() + "Value", MethodTypeDesc.of(desc(to)));
                code.return_(TypeKind.from(to));
            } else {
                code.checkcast(desc(to)).areturn();
            }
        });
    }

    private static Class<?> boxed(Class<?> primitive) {
        return java.lang.invoke.MethodType.methodType(primitive).wrap().returnType();
    }
}
