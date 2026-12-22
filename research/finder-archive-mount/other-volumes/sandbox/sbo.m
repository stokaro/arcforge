#import <AppKit/AppKit.h>
#include <stdio.h>
// sbo open URL | eject PATH | read PATH
int main(int argc, char **argv) { @autoreleasepool {
  setbuf(stdout, NULL);
  printf("sandbox %s\n", getenv("APP_SANDBOX_CONTAINER_ID") ?: "none");
  NSString *arg = @(argv[2]); NSWorkspace *space = NSWorkspace.sharedWorkspace; NSError *error = nil;
  if (!strcmp(argv[1], "eject")) {
    BOOL ok = [space unmountAndEjectDeviceAtURL:[NSURL fileURLWithPath:arg] error:&error];
    printf("eject %d %s\n", ok, error.description.UTF8String ?: ""); return !ok; }
  if (!strcmp(argv[1], "read")) { NSArray *a = [NSFileManager.defaultManager contentsOfDirectoryAtPath:arg error:&error]; printf("read %lu %s\n", a.count, error.localizedDescription.UTF8String ?: ""); return 0; }
  if (!strcmp(argv[1], "show")) { printf("show %d\n", [space openURL:[NSURL fileURLWithPath:arg]]); return 0; }
  NSURL *app = [space URLForApplicationWithBundleIdentifier:@"com.apple.DiskImageMounter"];
  printf("application %s\n", app.path.UTF8String ?: "none");
  NSWorkspaceOpenConfiguration *how = NSWorkspaceOpenConfiguration.configuration; how.activates = NO; how.promptsUserIfNeeded = NO; how.addsToRecentItems = NO;
  dispatch_semaphore_t done = dispatch_semaphore_create(0);
  [space openURLs:@[[NSURL URLWithString:arg]] withApplicationAtURL:app configuration:how completionHandler:^(NSRunningApplication *r, NSError *e) { printf("opened %d %s\n", r != nil, e.description.UTF8String ?: ""); dispatch_semaphore_signal(done); }];
  dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 30 * NSEC_PER_SEC)); return 0; } }
