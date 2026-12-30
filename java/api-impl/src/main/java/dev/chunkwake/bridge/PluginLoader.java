package dev.chunkwake.bridge;

import io.papermc.paper.plugin.configuration.PluginMeta;
import io.papermc.paper.plugin.provider.classloader.ConfiguredPluginClassLoader;
import io.papermc.paper.plugin.provider.classloader.PluginClassLoaderGroup;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.net.URL;
import java.net.URLClassLoader;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.jar.JarFile;
import java.util.logging.Logger;
import org.bukkit.plugin.InvalidDescriptionException;
import org.bukkit.plugin.PluginDescriptionFile;
import org.bukkit.plugin.java.JavaPlugin;

/**
 * Загрузчик одного плагина. Paper требует, чтобы {@link JavaPlugin} создавался
 * загрузчиком {@link ConfiguredPluginClassLoader}: конструктор плагина вызывает
 * {@link #init(JavaPlugin)}, где мы передаём плагину сервер и описание.
 */
final class PluginLoader extends io.papermc.paper.plugin.entrypoint.classloader.PaperPluginClassLoader
        implements ConfiguredPluginClassLoader {
    static {
        // Загрузчики ищут классы друг у друга: с замком на весь загрузчик два
        // плагина, ссылающиеся друг на друга из разных потоков, встали бы.
        ClassLoader.registerAsParallelCapable();
    }

    private final ChunkwakeServer server;
    private final PluginClassGroup group;
    final PluginDescriptionFile description;
    private final File file;
    private final File dataFolder;
    private JavaPlugin plugin;
    /** `loader:` и `bootstrapper:` из `paper-plugin.yml`; `null` — их нет. */
    private final String paperLoader;
    private final String bootstrapper;
    /** `dependencies.server` из `paper-plugin.yml`: в {@link PluginDescriptionFile} их нет. */
    final List<String> paperDependencies;
    private io.papermc.paper.plugin.bootstrap.PluginBootstrap bootstrap;

    PluginLoader(ChunkwakeServer server, File file, PluginDescriptionFile description, ClassLoader parent,
            PluginClassGroup group) throws IOException {
        super(file.getName(), new URL[] {file.toURI().toURL()}, parent);
        this.server = server;
        this.group = group;
        this.file = file;
        this.description = description;
        this.dataFolder = new File(file.getParentFile(), description.getName());
        Map<String, Object> paper = paperYaml(file);
        this.paperLoader = paper.get("loader") instanceof String s ? s : null;
        this.bootstrapper = paper.get("bootstrapper") instanceof String s ? s : null;
        this.paperPlugin = !paper.isEmpty();
        this.paperDependencies = paper.get("dependencies") instanceof Map<?, ?> scopes
                && scopes.get("server") instanceof Map<?, ?> named
                        ? named.keySet().stream().map(String::valueOf).toList() : List.of();
        this.legacy = new LegacyCode(description.getAPIVersion());
        this.jar = new JarFile(file, true, java.util.zip.ZipFile.OPEN_READ, Runtime.version());
        this.manifest = jar.getManifest();
        this.origin = file.toURI().toURL();
    }

    /** Поправка кода под нынешний API; jar открыт, пока жив загрузчик. */
    private final LegacyCode legacy;
    private final JarFile jar;
    private final java.util.jar.Manifest manifest;
    private final URL origin;

    /** Классы плагина — из его jar через {@link LegacyCode}, библиотеки — как у предка. */
    @Override
    protected Class<?> findClass(String name) throws ClassNotFoundException {
        var entry = jar.getJarEntry(name.replace('.', '/') + ".class");
        if (entry == null) {
            return super.findClass(name);
        }
        byte[] code;
        try (InputStream in = jar.getInputStream(entry)) {
            code = in.readAllBytes();
        } catch (IOException e) {
            throw new ClassNotFoundException(name, e);
        }
        try {
            code = legacy.adapt(code);
        } catch (RuntimeException e) {
            Bridge.log(1, "class " + name + " of " + file.getName() + " was not adapted: " + e);
        }
        int dot = name.lastIndexOf('.');
        if (dot > 0 && getDefinedPackage(name.substring(0, dot)) == null) {
            String pack = name.substring(0, dot);
            try {
                if (manifest == null) {
                    definePackage(pack, null, null, null, null, null, null, null);
                } else {
                    definePackage(pack, manifest, origin);
                }
            } catch (IllegalArgumentException race) {
                // Тот же пакет определил соседний поток.
            }
        }
        var source = new java.security.CodeSource(origin, entry.getCodeSigners());
        return defineClass(name, code, 0, code.length, source);
    }

    /** Есть `paper-plugin.yml`: в `/plugins` такой плагин — в «Paper Plugins». */
    final boolean paperPlugin;

    /**
     * Добавляет в classpath плагина библиотеки из `libraries:` его `plugin.yml`.
     *
     * Paper делает это до создания класса плагина; у нас тоже до {@link #create()},
     * иначе main-класс, который их использует, не загрузится.
     */
    void addDeclaredLibraries(Logger log) {
        for (URL url : Libraries.resolve(file, description.getLibraries(), log)) {
            addURL(url);
        }
    }

    /**
     * `loader:` из `paper-plugin.yml` (`io.papermc.paper.plugin.loader.PluginLoader`):
     * плагин сам добавляет библиотеки в classpath, обычно через
     * {@link io.papermc.paper.plugin.loader.library.impl.MavenLibraryResolver}.
     * Paper зовёт его до создания главного класса; без этого Veinminer падал на
     * `NoClassDefFoundError: de/miraculixx/kpaper/main/KPaper`.
     */
    void runPaperLoader(Logger log) throws ReflectiveOperationException {
        if (paperLoader == null || librariesLoaded) {
            return;
        }
        librariesLoaded = true;
        var loader = (io.papermc.paper.plugin.loader.PluginLoader)
                Class.forName(paperLoader, true, this).getDeclaredConstructor().newInstance();
        List<io.papermc.paper.plugin.loader.library.ClassPathLibrary> libraries = new ArrayList<>();
        var context = context();
        loader.classloader(new io.papermc.paper.plugin.loader.PluginClasspathBuilder() {
            @Override
            public io.papermc.paper.plugin.loader.PluginClasspathBuilder addLibrary(
                    io.papermc.paper.plugin.loader.library.ClassPathLibrary library) {
                libraries.add(library);
                return this;
            }

            @Override
            public io.papermc.paper.plugin.bootstrap.PluginProviderContext getContext() {
                return context;
            }
        });
        int before = getURLs().length;
        for (var library : libraries) {
            library.register(path -> {
                try {
                    addURL(path.toUri().toURL());
                } catch (IOException e) {
                    throw new io.papermc.paper.plugin.loader.library.LibraryLoadingException(
                            "library " + path + ": " + e, e);
                }
            });
        }
        int added = getURLs().length - before;
        log.fine(() -> "plugin " + file.getName() + ": " + added + " library jar(s) from " + paperLoader);
    }

    /**
     * `bootstrapper:` из `paper-plugin.yml`: `bootstrap` до создания плагина
     * (регистрация команд и реестров через менеджер жизненного цикла), затем
     * `createPlugin` создаёт главный класс.
     */
    void runBootstrapper() throws ReflectiveOperationException {
        if (bootstrapError != null) {
            throw bootstrapError;
        }
        if (bootstrapper == null || bootstrap != null) {
            return;
        }
        try {
            startBootstrapper();
        } catch (ReflectiveOperationException e) {
            bootstrapError = e;
            throw e;
        } catch (RuntimeException | LinkageError e) {
            bootstrapError = new java.lang.reflect.InvocationTargetException(e);
            throw bootstrapError;
        }
    }

    /** Ошибка {@code bootstrap}: повторный запуск не нужен, плагин не создаётся. */
    private ReflectiveOperationException bootstrapError;
    private boolean librariesLoaded;

    private void startBootstrapper() throws ReflectiveOperationException {
        bootstrap = (io.papermc.paper.plugin.bootstrap.PluginBootstrap)
                Class.forName(bootstrapper, true, this).getDeclaredConstructor().newInstance();
        bootstrap.bootstrap(context());
    }

    private io.papermc.paper.plugin.bootstrap.BootstrapContext context() {
        String name = description.getName();
        var lifecycle = Lifecycle.<io.papermc.paper.plugin.bootstrap.BootstrapContext>manager(name);
        return new io.papermc.paper.plugin.bootstrap.BootstrapContext() {
            @Override
            public PluginMeta getConfiguration() {
                return description;
            }

            @Override
            public PluginMeta getPluginMeta() {
                return description;
            }

            @Override
            public Path getDataDirectory() {
                return dataFolder.toPath();
            }

            @Override
            public net.kyori.adventure.text.logger.slf4j.ComponentLogger getLogger() {
                return net.kyori.adventure.text.logger.slf4j.ComponentLogger.logger(name);
            }

            @Override
            public Path getPluginSource() {
                return file.toPath();
            }

            @Override
            public io.papermc.paper.plugin.lifecycle.event.LifecycleEventManager<
                            io.papermc.paper.plugin.bootstrap.BootstrapContext>
                    getLifecycleManager() {
                return lifecycle;
            }
        };
    }

    /** Ключи `paper-plugin.yml`, которых нет в {@link PluginDescriptionFile}. */
    @SuppressWarnings("unchecked")
    private static Map<String, Object> paperYaml(File jar) throws IOException {
        try (JarFile jf = new JarFile(jar)) {
            var entry = jf.getEntry("paper-plugin.yml");
            if (entry == null) {
                return Map.of();
            }
            try (InputStream in = jf.getInputStream(entry)) {
                Object root = new org.yaml.snakeyaml.Yaml().load(in);
                return root instanceof Map<?, ?> m ? (Map<String, Object>) m : Map.of();
            }
        }
    }

    /** Сколько библиотек плагин объявил в `libraries:` — для журнала до загрузки. */
    /**
     * Зависимости из `paper-plugin.yml` (`dependencies.bootstrap/server`).
     * Paper учитывает их в порядке загрузки: `load: BEFORE` — зависимость
     * раньше плагина, `load: AFTER` — позже. `PluginDescriptionFile` эти
     * ключи не читает, поэтому разбираем сами: CustomDiscs объявляет
     * voicechat и packetevents обязательными и ждёт их сервисы в onEnable.
     */
    record PaperDeps(List<String> requiredBefore, List<String> requiredAfter,
            List<String> optionalBefore, List<String> optionalAfter) {
        static final PaperDeps NONE =
                new PaperDeps(List.of(), List.of(), List.of(), List.of());
    }

    static PaperDeps paperDeps(File jar) throws IOException {
        Object deps = paperYaml(jar).get("dependencies");
        if (!(deps instanceof Map<?, ?> scopes)) {
            return PaperDeps.NONE;
        }
        List<String> requiredBefore = new ArrayList<>();
        List<String> requiredAfter = new ArrayList<>();
        List<String> optionalBefore = new ArrayList<>();
        List<String> optionalAfter = new ArrayList<>();
        for (Object scope : scopes.values()) {
            if (!(scope instanceof Map<?, ?> entries)) {
                continue;
            }
            for (Map.Entry<?, ?> e : entries.entrySet()) {
                String name = String.valueOf(e.getKey());
                boolean required = true;
                boolean before = true;
                if (e.getValue() instanceof Map<?, ?> spec) {
                    if (spec.get("required") instanceof Boolean b) {
                        required = b;
                    }
                    Object load = spec.get("load");
                    if (load != null) {
                        before = !"AFTER".equalsIgnoreCase(String.valueOf(load));
                    }
                }
                if (required) {
                    (before ? requiredBefore : requiredAfter).add(name);
                } else {
                    (before ? optionalBefore : optionalAfter).add(name);
                }
            }
        }
        return new PaperDeps(List.copyOf(requiredBefore), List.copyOf(requiredAfter),
                List.copyOf(optionalBefore), List.copyOf(optionalAfter));
    }

    int declaredLibraryCount() {
        List<String> declared = description.getLibraries();
        return declared == null ? 0 : declared.size();
    }

    /** `plugin.yml` (или `paper-plugin.yml`) из jar. */
    static PluginDescriptionFile describe(File jar) throws IOException, InvalidDescriptionException {
        try (JarFile jf = new JarFile(jar)) {
            // Paper: если в jar есть paper-plugin.yml, он полностью заменяет
            // plugin.yml. Именно так MiniMOTD выбирает MiniMOTDPaper вместо
            // Spigot-заглушки MiniMOTDStub, которая отключается с "switch to Paper".
            var paper = jf.getEntry("paper-plugin.yml");
            if (paper != null) {
                try (InputStream in = jf.getInputStream(paper)) {
                    PluginDescriptionFile desc = new PluginDescriptionFile(in);
                    if (desc.getMain() != null && !desc.getMain().isBlank()) {
                        return desc;
                    }
                } catch (InvalidDescriptionException ignored) {
                    // Неполный paper-plugin.yml: не теряем плагин, пробуем plugin.yml.
                }
            }
            var entry = jf.getEntry("plugin.yml");
            if (entry == null) {
                throw new InvalidDescriptionException("no plugin.yml");
            }
            try (InputStream in = jf.getInputStream(entry)) {
                return new PluginDescriptionFile(in);
            }
        }
    }

    JavaPlugin create() throws ReflectiveOperationException {
        if (bootstrap != null) {
            return bootstrap.createPlugin(context());
        }
        Class<?> main = Class.forName(description.getMain(), true, this);
        return (JavaPlugin) main.getDeclaredConstructor().newInstance();
    }

    @Override
    public void init(JavaPlugin plugin) {
        this.plugin = plugin;
        Logger logger = Logger.getLogger(description.getName());
        plugin.init(server.api, description, dataFolder, file, this, description, logger);
    }

    @Override
    public JavaPlugin getPlugin() {
        return plugin;
    }

    @Override
    public PluginMeta getConfiguration() {
        return description;
    }

    /**
     * Ресурсы плагина: сначала его собственный jar, затем родитель.
     *
     * <p>Стандартный {@link URLClassLoader#getResource} идёт parent-first, а у нас
     * в родителях лежит загрузчик ViaVersion. Из-за этого
     * {@code getResource("plugin.yml")} у VoxyServerSide возвращал
     * {@code ViaVersion.jar!/plugin.yml} (там нет lss-minecraft-dependency), и
     * плагин отключался с «version is missing». Paper изолирует ресурсы
     * плагинов, поэтому ищем в своём jar первыми.
     */
    @Override
    public URL getResource(String name) {
        URL own = findResource(name);
        if (own != null) {
            return own;
        }
        ClassLoader parent = getParent();
        return parent == null ? null : parent.getResource(name);
    }

    @Override
    public java.io.InputStream getResourceAsStream(String name) {
        URL own = findResource(name);
        if (own != null) {
            try {
                return own.openStream();
            } catch (IOException e) {
                return null;
            }
        }
        ClassLoader parent = getParent();
        return parent == null ? null : parent.getResourceAsStream(name);
    }

    @Override
    public java.util.Enumeration<URL> getResources(String name) throws IOException {
        List<URL> found = new ArrayList<>();
        java.util.Enumeration<URL> own = findResources(name);
        while (own.hasMoreElements()) {
            found.add(own.nextElement());
        }
        ClassLoader parent = getParent();
        if (parent != null) {
            java.util.Enumeration<URL> rest = parent.getResources(name);
            while (rest.hasMoreElements()) {
                URL url = rest.nextElement();
                if (!found.contains(url)) {
                    found.add(url);
                }
            }
        }
        return java.util.Collections.enumeration(found);
    }

    @Override
    protected Class<?> loadClass(String name, boolean resolve) throws ClassNotFoundException {
        return loadClass(name, resolve, true, true);
    }

    /**
     * Родитель (API, Via), затем свой jar и библиотеки, затем — при
     * {@code checkGlobal} — jar других плагинов ({@link PluginClassGroup}).
     * Библиотеки лежат в том же classpath, что и jar, поэтому
     * {@code checkLibraries} их не отделяет.
     */
    @Override
    public Class<?> loadClass(String name, boolean resolve, boolean checkGlobal, boolean checkLibraries)
            throws ClassNotFoundException {
        synchronized (getClassLoadingLock(name)) {
            Class<?> c = findLoadedClass(name);
            if (c == null) {
                try {
                    c = getParent().loadClass(name);
                } catch (ClassNotFoundException ignored) {
                    // Нет у родителя — ищем у себя.
                }
            }
            if (c == null) {
                try {
                    c = findClass(name);
                } catch (ClassNotFoundException ignored) {
                    // Нет в своём jar — ищем у других плагинов.
                }
            }
            if (c == null && checkGlobal && group != null) {
                c = group.getClassByName(name, resolve, this);
            }
            if (c == null) {
                throw new ClassNotFoundException(name);
            }
            if (resolve) {
                resolveClass(c);
            }
            return c;
        }
    }

    @Override
    public PluginClassLoaderGroup getGroup() {
        return group;
    }

    @Override
    public void close() throws IOException {
        if (group != null) {
            group.remove(this);
        }
        jar.close();
        super.close();
    }
}
