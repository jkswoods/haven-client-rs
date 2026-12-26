#import <Foundation/Foundation.h>
#import <UserNotifications/UserNotifications.h>

// The same state codes as alerts.rs. No member information, links or message
// text go to Notification Center. Its delegate is weakly held by the system.
typedef void (*NoticeCallback)(uint8_t, uint64_t);
static NoticeCallback report;
static uint64_t current;
static BOOL allowed;
static NSString *noticeId(uint64_t token) {
    return [NSString stringWithFormat:@"haven-%llu", (unsigned long long)token];
}
static void clearNotice(uint64_t token) {
    if (!token) return;
    NSArray *ids = @[noticeId(token)];
    UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
    [center removePendingNotificationRequestsWithIdentifiers:ids];
    [center removeDeliveredNotificationsWithIdentifiers:ids];
}

@interface HavenAlertDelegate : NSObject <UNUserNotificationCenterDelegate>
@end
@implementation HavenAlertDelegate
- (void)userNotificationCenter:(UNUserNotificationCenter *)center
        didReceiveNotificationResponse:(UNNotificationResponse *)response
        withCompletionHandler:(void (^)(void))done {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (current && report &&
            [response.actionIdentifier isEqualToString:UNNotificationDefaultActionIdentifier] &&
            [response.notification.request.identifier isEqualToString:noticeId(current)]) {
            report(4, current);
        }
        done();
    });
}
@end
static HavenAlertDelegate *observer;

void haven_notices_start(NoticeCallback callback) {
    report = callback;
    allowed = NO;
    // Accessing the center without an app bundle can raise an exception.
    NSBundle *bundle = NSBundle.mainBundle;
    if (![bundle.bundleIdentifier isEqualToString:@"org.havenclient.native"] ||
        ![bundle.bundlePath.pathExtension isEqualToString:@"app"]) {
        report(3, 0);
        return;
    }
    if (!observer) observer = [HavenAlertDelegate new];
    UNUserNotificationCenter *center = UNUserNotificationCenter.currentNotificationCenter;
    center.delegate = observer;
    [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert
        completionHandler:^(BOOL granted, NSError *error) {
            dispatch_async(dispatch_get_main_queue(), ^{
                allowed = granted && !error;
                report(error ? 3 : granted ? 1 : 2, 0);
            });
        }];
}

void haven_notices_post(uint64_t token, const char *text) {
    clearNotice(current);
    current = 0;
    if (!allowed || !token || !text) return;
    current = token;
    UNMutableNotificationContent *content = [UNMutableNotificationContent new];
    content.title = @"Haven Native";
    content.body = [NSString stringWithUTF8String:text];
    content.sound = nil;
    UNNotificationRequest *request = [UNNotificationRequest requestWithIdentifier:noticeId(token)
                                                                        content:content trigger:nil];
    [UNUserNotificationCenter.currentNotificationCenter addNotificationRequest:request
        withCompletionHandler:^(NSError *error) {
            dispatch_async(dispatch_get_main_queue(), ^{
                if (current != token) clearNotice(token);
                else if (error) report(3, 0);
            });
        }];
}
