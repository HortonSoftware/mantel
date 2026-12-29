import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "app.mantel.phone"
    compileSdk = 37
    // Said here, or Gradle takes another one and installs it.
    buildToolsVersion = "37.0.0"
    defaultConfig {
        applicationId = "app.mantel.phone"
        // Android 13. The light sleep can be asked about from here on.
        minSdk = 33
        targetSdk = 37
        versionCode = 5
        versionName = "0.4.1"
    }
    buildTypes {
        release {
            // Android's own key for tests, so that anybody can build it. scripts/phone-release.ps1 signs the one for everybody anew.
            signingConfig = signingConfigs.getByName("debug")
            // Compose is large, and little of it is used. Nothing of ours is looked up by its name but what the manifest says, and that stays.
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
            // Not where it was built from.
            vcsInfo.include = false
        }
    }
    buildFeatures { compose = true }
    testOptions.unitTests.isIncludeAndroidResources = true
    compileOptions { sourceCompatibility = JavaVersion.VERSION_17; targetCompatibility = JavaVersion.VERSION_17 }
    // Nothing in the file about how it was built.
    dependenciesInfo { includeInApk = false; includeInBundle = false }
}
kotlin { compilerOptions { jvmTarget = JvmTarget.JVM_17; allWarningsAsErrors = true } }

// The licences, for the page in the settings.
abstract class Licences : DefaultTask() {
    @get:InputFiles @get:PathSensitive(PathSensitivity.NONE) abstract val from: ConfigurableFileCollection
    @get:OutputDirectory abstract val to: DirectoryProperty
    @TaskAction fun write() = to.get().asFile.resolve("licences.txt").writeText(from.files.joinToString("\n\n") { it.readText().replace("\r\n", "\n").trim('\n') })
}
val licences = tasks.register<Licences>("licences") { from.from("others.txt", "../../crates/compose/LICENSE-APACHE", "../../LICENSE") }
androidComponents { onVariants { it.sources.assets?.addGeneratedSourceDirectory(licences, Licences::to) } }

dependencies {
    implementation(project(":link"))
    // Later ones want platform 37.1.
    implementation(platform("androidx.compose:compose-bom:2026.09.00"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.13.1")

    // The screens are drawn and looked at on this computer, without a phone. None of it is in the app.
    testImplementation(platform("androidx.compose:compose-bom:2026.09.00"))
    testImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
    testImplementation("org.robolectric:robolectric:4.18.1")
    testImplementation("io.github.takahirom.roborazzi:roborazzi:1.84.0")
    testImplementation("io.github.takahirom.roborazzi:roborazzi-compose:1.84.0")
    testImplementation("junit:junit:4.13.2")
}

tasks.withType<Test>().configureEach {
    maxHeapSize = "2g"
    systemProperty("robolectric.graphicsMode", "NATIVE")
    systemProperty("robolectric.pixelCopyRenderMode", "hardware")
    systemProperty("roborazzi.test.record", "true")
    systemProperty("shots", layout.buildDirectory.dir("shots").get().asFile.path)
    testLogging { events("passed", "failed", "skipped"); exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL }
}
