# Step 5: which device and build the lab gave. The values stay in the file; the log gets sizes only.
file="$D/05-device-facts.txt"
{
  echo "ro.product.model=$(getprop ro.product.model)"
  echo "ro.build.version.release=$(getprop ro.build.version.release)"
  echo "ro.build.version.sdk=$(getprop ro.build.version.sdk)"
  echo "ro.build.fingerprint=$(getprop ro.build.fingerprint)"
  echo "ro.build.type=$(getprop ro.build.type)"
  echo "firebase.test.lab=$(getprop firebase.test.lab)"
} > "$file" 2>&1
echo "facts_bytes=$(bytes "$file") facts_lines=$(lines "$file")"
echo "model_empty=$(grep -c -x 'ro.product.model=' "$file" || true)"
