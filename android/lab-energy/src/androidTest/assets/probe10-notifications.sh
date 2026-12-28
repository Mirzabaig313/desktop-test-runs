# The notification records of the app: an empty count means nothing was posted. PKG may hold several
# packages joined by `|`.
file="$D/$PREFIX-notifications-$STAGE.txt"
dumpsys notification 2> /dev/null | grep -E "NotificationRecord\(.*pkg=($PKG) " > "$file"
echo "notification_records_$STAGE=$(lines "$file")"
