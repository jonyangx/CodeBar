plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val minimumApi = 26
val codebarNdk = "27.2.12479018"
val codebarAbis = providers.gradleProperty("codebarAbis").orElse("arm64-v8a").get()
    .split(",").map(String::trim).distinct()
require(codebarAbis.all { it in setOf("arm64-v8a", "x86_64", "armeabi-v7a", "x86") }) {
    "codebarAbis must be a comma-separated list of Android ABI names"
}

val jniOutput = layout.buildDirectory.dir("generated/codebar/jniLibs")

android {
    namespace = "io.codebar.android"
    compileSdk = 35
    ndkVersion = codebarNdk

    defaultConfig {
        applicationId = "io.codebar.android"
        minSdk = minimumApi
        targetSdk = 35
        versionCode = 1
        versionName = "0.2.0"
        ndk.abiFilters.addAll(codebarAbis)
    }

    sourceSets.getByName("main").jniLibs.srcDir(jniOutput)
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin {
    jvmToolchain(17)
}

dependencies {
    implementation("androidx.appcompat:appcompat:1.7.0")
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.lifecycle:lifecycle-livedata-ktx:2.8.7")
    implementation("com.google.android.material:material:1.12.0")
    testImplementation("junit:junit:4.13.2")
}

val webDirectory = rootProject.layout.projectDirectory.dir("../web")
val nativeDirectory = rootProject.layout.projectDirectory.dir("native")
val repositoryDirectory = rootProject.layout.projectDirectory.dir("..")
val webOutput = rootProject.layout.projectDirectory.dir(".generated/web")
val sdkDirectory = androidComponents.sdkComponents.sdkDirectory
val npm = if (System.getProperty("os.name").startsWith("Windows")) {
    listOf("cmd", "/d", "/c", "npm.cmd")
} else {
    listOf("npm")
}

val installWebDependencies by tasks.registering(Exec::class) {
    workingDir(webDirectory.asFile)
    commandLine(npm + "ci")
    inputs.files(webDirectory.file("package.json"), webDirectory.file("package-lock.json"))
    outputs.dir(webDirectory.dir("node_modules"))
}

val buildAndroidWeb by tasks.registering(Exec::class) {
    dependsOn(installWebDependencies)
    workingDir(webDirectory.asFile)
    commandLine(npm + listOf("run", "build:android"))
    inputs.files(fileTree(webDirectory.asFile) {
        exclude("node_modules/**", "dist/**")
    })
    outputs.dir(webOutput)
}

val buildAndroidNative by tasks.registering(Exec::class) {
    dependsOn(buildAndroidWeb)
    workingDir(nativeDirectory.asFile)
    val output = jniOutput.get().asFile
    commandLine(
        listOf("cargo", "ndk") + codebarAbis.flatMap { listOf("-t", it) } +
            listOf("-P", minimumApi.toString(), "-o", output.absolutePath, "build", "--locked", "--release")
    )
    inputs.dir(webOutput)
    inputs.files(fileTree(nativeDirectory.asFile) { exclude("target/**") })
    inputs.files(repositoryDirectory.file("Cargo.toml"), repositoryDirectory.file("Cargo.lock"))
    inputs.dir(repositoryDirectory.dir("src"))
    inputs.property("abis", codebarAbis)
    inputs.property("minimumApi", minimumApi)
    inputs.property("ndkVersion", codebarNdk)
    outputs.dir(jniOutput)
    doFirst {
        val sdk = sdkDirectory.get().asFile
        environment("ANDROID_NDK_HOME", sdk.resolve("ndk/$codebarNdk"))
        output.deleteRecursively()
    }
}

tasks.named("preBuild") {
    dependsOn(buildAndroidNative)
}
