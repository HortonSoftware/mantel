// All that does not need Android: what is said, what is there, the line. It runs and is tested on a computer.
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins { id("org.jetbrains.kotlin.jvm") }

java { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
kotlin { compilerOptions { jvmTarget = JvmTarget.JVM_17; allWarningsAsErrors = true } }

dependencies {
    // Android has it already.
    compileOnly("org.json:json:20261213")
    testImplementation("org.json:json:20261213")
    testImplementation(kotlin("test"))
    // The TLS of Android, for this computer.
    testImplementation("org.conscrypt:conscrypt-openjdk-uber:2.10.0")
}

tasks.test {
    useJUnitPlatform()
    systemProperty("samples", rootDir.resolve("../crates/phone/samples").path)
    jvmArgs("--enable-native-access=ALL-UNNAMED")
    inputs.dir(rootDir.resolve("../crates/phone/samples"))
    testLogging { events("passed", "failed", "skipped"); exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL }
}

// For `cargo test -p mantel-phone --test kotlin -- --ignored`: the made-up phone, as a list of files to run it from.
tasks.register("madeUpPhone") {
    val files = sourceSets.test.get().runtimeClasspath
    val to = layout.buildDirectory.file("made-up-phone.txt")
    dependsOn(files)
    inputs.files(files)
    outputs.file(to)
    doLast { to.get().asFile.writeText(files.asPath) }
}
