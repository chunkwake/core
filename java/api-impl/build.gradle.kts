val paperApi: String by rootProject.extra

dependencies {
    "implementation"(paperApi)
    // Настоящие библиотеки Mojang, на которые рассчитаны Paper-плагины:
    // DFU (Codec/JsonOps/RecordCodecBuilder) и Brigadier (аргументы команд).
    // Версии те же, что у 26.3; jar-ы уже в Gradle-кэше.
    "implementation"("com.mojang:datafixerupper:10.0.21")
    "implementation"("com.mojang:brigadier:1.3.11")
    // Провайдер SLF4J 2.x. Без него SLF4J пишет в stderr три строки
    // «No SLF4J providers were found»: API плагинов (и библиотеки, которые
    // плагины объявляют в `libraries:`) логируют через SLF4J, а реализации
    // в classpath не было. Бэкенд — log4j-api, он уже едет с paper-api.
    "runtimeOnly"("org.apache.logging.log4j:log4j-slf4j2-impl:2.26.0")
    // Netty: на Paper он есть в classpath сервера, и плагины рассчитывают на
    // него (JourneyMap падает с NoClassDefFoundError io/netty/buffer/ByteBuf).
    // Версия та же, что у ванильного 26.3 (`META-INF/libraries.list`), чтобы
    // не ловить несовместимость с нативными транспорт-библиотеками.
    val netty = "4.2.16.Final"
    "compileOnly"("io.netty:netty-transport:$netty")
    "compileOnly"("io.netty:netty-codec-base:$netty")
    "testImplementation"("io.netty:netty-transport:$netty")
    "runtimeOnly"("io.netty:netty-buffer:$netty")
    "runtimeOnly"("io.netty:netty-common:$netty")
    "runtimeOnly"("io.netty:netty-transport:$netty")
    "runtimeOnly"("io.netty:netty-resolver:$netty")
    "runtimeOnly"("io.netty:netty-handler:$netty")
    "runtimeOnly"("io.netty:netty-codec-base:$netty")
    "runtimeOnly"("io.netty:netty-codec-compression:$netty")
    // SQLite JDBC: настоящий Paper кладёт его в libraries, поэтому плагины
    // (GrimAC datastore, WorldGuard profile cache) ожидают org.sqlite.JDBC
    // в classpath. Без него они пишут «SQLite JDBC driver missing» и
    // отключают хранилище.
    "runtimeOnly"("org.xerial:sqlite-jdbc:3.45.3.0")
    // ASM: Paper держит его в libraries; CraftEngine генерирует блоки через ASM.
    "implementation"("org.ow2.asm:asm:9.8")
    // geantyref: Paper держит его на classpath сервера. Configurate
    // (в том числе встроенный в MiniMOTD) грузит
    // io.leangen.geantyref.TypeToken из родительского загрузчика; без него
    // MiniMOTDPaper падает с NoClassDefFoundError до чтения конфига.
    "runtimeOnly"("io.leangen.geantyref:geantyref:1.3.16")
}

// Классы ванили, которые на сервере берутся из `api/game-classes.jar`: в jar
// моста не попадают, см. src/game/README.md.
val gameSources = file("src/game/java")
sourceSets.named("main") {
    java.srcDir(gameSources)
}

val gameClasses = fileTree(gameSources) { include("**/*.java") }.files.flatMap {
    val name = it.relativeTo(gameSources).invariantSeparatorsPath.removeSuffix(".java")
    listOf("$name.class", "$name\$*.class")
}

tasks.named<Jar>("jar") {
    archiveFileName.set("chunkwake-api.jar")
    exclude(gameClasses)
}

// Те же описания отдельным jar. Он лежит в `libs/`, а это в classpath позже
// `game-classes.jar`: есть ванильный jar — работают настоящие классы, нет его —
// мост всё равно запускается (без них падал весь слой плагинов).
val gameStubs by tasks.registering(Jar::class) {
    archiveFileName.set("game-stubs.jar")
    destinationDirectory.set(layout.buildDirectory.dir("game-stubs"))
    from(sourceSets.named("main").map { it.output })
    include(gameClasses)
}

// --- Генерация провайдеров ServiceLoader -----------------------------------
//
// Часть paper-api ищется через ServiceLoader, а сами интерфейсы объявлены
// package-private: реализовать их можно только классом в пакете paper-api.
// Пишем такие классы генератором, а не руками: их сотня методов, и они
// меняются с каждой версией paper-api. Источник правды — paper-api.jar,
// поэтому при обновлении версии всё перегенерируется само.

val toolsDir = rootProject.layout.projectDirectory.dir("tools")
val generatedDir = layout.buildDirectory.dir("generated/providers")
val toolsClasses = layout.buildDirectory.dir("generated/provider-tools")

/** Компиляция самого генератора: ему нужен paper-api в classpath для рефлексии. */
val compileProviderTools by tasks.registering(JavaCompile::class) {
    description = "Компилирует генератор провайдеров"
    source = fileTree(toolsDir) { include("*.java") }
    classpath = configurations.named("compileClasspath").get() + files(toolsDir)
    destinationDirectory.set(toolsClasses)
    options.encoding = "UTF-8"
    // Генератор разбирает paper-api рефлексией, сам он пишется на том же Java.
    options.release.set(21)
}

val generateProviders by tasks.registering(JavaExec::class) {
    group = "build"
    description = "Генерирует реализации ServiceLoader-провайдеров paper-api"
    dependsOn(compileProviderTools)
    classpath = files(toolsClasses, configurations.named("compileClasspath"))
    mainClass.set("GenProviders")
    argumentProviders.add(CommandLineArgumentProvider {
        listOf(
            configurations.named("compileClasspath").get()
                .first { it.name.startsWith("paper-api") }.absolutePath,
            generatedDir.get().dir("java").asFile.absolutePath,
            generatedDir.get().dir("resources").asFile.absolutePath,
        )
    })
    inputs.files(configurations.named("compileClasspath"))
    inputs.files(fileTree(toolsDir) { include("*.java") })
    outputs.dir(generatedDir)
}

/**
 * Патч Brigadier как в Paper: CommandNode.requirement становится public.
 * Плагины, собранные против Paper (DreamDisplays), читают это поле напрямую;
 * в ванильном brigadier.jar оно private. Патченый класс кладём в API-jar,
 * который стоит первым в classpath и перекрывает обычный brigadier.
 */
val patchedBrigadier = layout.buildDirectory.dir("generated/brigadier")

val patchBrigadier by tasks.registering(JavaExec::class) {
    description = "Делает CommandNode.requirement public (патч Paper)"
    dependsOn(compileProviderTools)
    classpath = files(toolsClasses)
    mainClass.set("PatchBrigadier")
    val brigadier = configurations.named("compileClasspath").get()
        .first { it.name.startsWith("brigadier") }
    args(brigadier.absolutePath, patchedBrigadier.get().asFile.absolutePath)
    inputs.file(brigadier)
    outputs.dir(patchedBrigadier)
}

/**
 * Генерирует настоящий класс мира: `WorldApi extends CraftWorld implements World`
 * с делегированием в `WorldImpl` через `Stub.within`. Нужен плагинам, которые
 * кастуют World к CraftWorld (squaremap): java-прокси не может наследовать класс.
 */
val worldApiDir = layout.buildDirectory.dir("generated/world-api")

val generateWorldApi by tasks.registering(JavaExec::class) {
    description = "Генерирует WorldApi (настоящий класс мира поверх WorldImpl)"
    dependsOn(compileProviderTools)
    classpath = files(toolsClasses, configurations.named("compileClasspath"))
    mainClass.set("GenWorldApi")
    args(worldApiDir.get().dir("java").asFile.absolutePath)
    inputs.files(fileTree(toolsDir) { include("*.java") })
    outputs.dir(worldApiDir)
}

sourceSets.named("main") {
    java.srcDir(generatedDir.map { it.dir("java") })
    java.srcDir(worldApiDir.map { it.dir("java") })
    resources.srcDir(generatedDir.map { it.dir("resources") })
    resources.srcDir(patchedBrigadier)
}

tasks.named<JavaCompile>("compileJava") {
    dependsOn(generateProviders, generateWorldApi)
}

tasks.named<ProcessResources>("processResources") {
    dependsOn(generateProviders, patchBrigadier)
}

// Готовый к запуску каталог: сервер берёт из него classpath JVM.
tasks.register<Sync>("dist") {
    from(tasks.named("jar"))
    from(configurations.named("runtimeClasspath")) {
        into("libs")
    }
    from(gameStubs) {
        into("libs")
    }
    into(rootProject.layout.projectDirectory.dir("dist"))
    // Соседние подпроекты кладут сюда своё: `plugins/` и `via/`.
    preserve {
        include("plugins/**", "via/**")
    }
}

// Тесты моста: то, что проверяется без JVM сервера (порядок плагинов, загрузчики).
dependencies {
    "testImplementation"("org.junit.jupiter:junit-jupiter:5.11.4")
    "testRuntimeOnly"("org.junit.platform:junit-platform-launcher:1.11.4")
}

tasks.named<Test>("test") {
    useJUnitPlatform()
    // LegacyEnums правит Class.enumConstantDirectory (java.base/java.lang).
    jvmArgs("--add-opens=java.base/java.lang=ALL-UNNAMED")
}
