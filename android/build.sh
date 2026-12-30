#!/bin/sh
# Builds the Android app without Gradle: android/build/break-it-down.apk
# Needs a JDK (17 or later), curl and, in $ANDROID_HOME, the packages "platforms;android-34" and "build-tools;34.0.0".
set -eu
cd "$(dirname "$0")"
sdk="${ANDROID_HOME:?set it to the folder of the Android SDK}"
tools="$sdk/build-tools/34.0.0"
android="$sdk/platforms/android-34/android.jar"
# Signs the app. An update installs over the old one only if it has the same key, so keep it.
key="${BID_ANDROID_KEY:-$HOME/.local/share/bid-android/key.p12}"

rm -rf build/classes build/gen build/dex
mkdir -p build/classes build/gen build/dex build/lib
zxing=build/lib/zxing-core-3.5.3.jar
[ -f "$zxing" ] || { curl -fsSL -o "$zxing.part" https://repo1.maven.org/maven2/com/google/zxing/core/3.5.3/core-3.5.3.jar && mv "$zxing.part" "$zxing"; }

"$tools/aapt2" compile --dir res -o build/res.zip
"$tools/aapt2" link -I "$android" --manifest AndroidManifest.xml --java build/gen -o build/unsigned.apk build/res.zip
# With -parameters, because this d8 fails on the unnamed ones that newer Javas write for inner classes.
javac -parameters -nowarn -Xlint:-options --release 17 -cp "$android:$zxing" -d build/classes $(find src build/gen -name '*.java')
"$tools/d8" --release --min-api 29 --lib "$android" --output build/dex $(find build/classes -name '*.class') "$zxing"
(cd build/dex && jar uf ../unsigned.apk classes.dex)
"$tools/zipalign" -f 4 build/unsigned.apk build/aligned.apk

if [ ! -f "$key" ]; then
  mkdir -p "$(dirname "$key")"
  keytool -genkeypair -keystore "$key" -storetype PKCS12 -storepass breakitdown -alias app -keyalg RSA -keysize 3072 -validity 10000 -dname "CN=Break It Down"
  chmod 600 "$key"
fi
"$tools/apksigner" sign --ks "$key" --ks-pass pass:breakitdown --out build/break-it-down.apk build/aligned.apk
echo "Built android/build/break-it-down.apk"
