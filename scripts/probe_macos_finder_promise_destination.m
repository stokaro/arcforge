#import "probe_macos_finder_promise_destination.h"

@implementation FinderProbeSourceView

// Used only by the deprecated drag source in the standalone Finder probe.
- (NSDragOperation)draggingSourceOperationMaskForLocal:(BOOL)local {
    return local ? NSDragOperationNone : NSDragOperationCopy | NSDragOperationGeneric;
}
@end

@implementation FinderProbePromise {
    NSString *_name;
    NSData *_contents;
    NSURL *_directory;
    BOOL _askAboutConflict;
    BOOL _cancelQuietly;
    NSOperationQueue *_queue;
}

- (instancetype)initWithName:(NSString *)name contents:(NSData *)contents
                       directory:(NSURL *)directory askAboutConflict:(BOOL)askAboutConflict
                         queue:(NSOperationQueue *)queue cancelQuietly:(BOOL)cancelQuietly {
    self = [super init];
    if (self) {
        _name = [name copy];
        _contents = [contents copy];
        _directory = [directory URLByResolvingSymlinksInPath];
        _askAboutConflict = askAboutConflict;
        _cancelQuietly = cancelQuietly;
        _queue = queue;
    }
    return self;
}

- (NSString *)filePromiseProvider:(NSFilePromiseProvider *)provider fileNameForType:(NSString *)type {
    (void)provider;
    (void)type;
    return _name;
}

- (NSOperationQueue *)operationQueueForFilePromiseProvider:(NSFilePromiseProvider *)provider {
    (void)provider;
    return _queue;
}

- (void)filePromiseProvider:(NSFilePromiseProvider *)provider
          writePromiseToURL:(NSURL *)url
          completionHandler:(void (^)(NSError * _Nullable))complete {
    (void)provider;
    NSLog(@"modern destination: %@", url.lastPathComponent);
    if (!url.isFileURL || ![url.URLByDeletingLastPathComponent.URLByResolvingSymlinksInPath.path isEqual:_directory.path]) {
        complete([NSError errorWithDomain:NSCocoaErrorDomain code:NSUserCancelledError userInfo:nil]);
        return;
    }
    if (_cancelQuietly) {
        complete([NSError errorWithDomain:NSCocoaErrorDomain code:NSUserCancelledError userInfo:nil]);
        NSLog(@"modern batch sibling canceled: %@", url.lastPathComponent);
        return;
    }
    if (_askAboutConflict && ![url.lastPathComponent isEqual:_name]) {
        NSURL *existing = [_directory URLByAppendingPathComponent:_name];
        NSData *original = [@"original bytes\n" dataUsingEncoding:NSUTF8StringEncoding];
        if (![[NSData dataWithContentsOfURL:existing] isEqualToData:original]) {
            NSLog(@"modern choice: original fixture did not match");
            complete([NSError errorWithDomain:NSCocoaErrorDomain code:NSUserCancelledError userInfo:nil]);
            return;
        }
        __block NSModalResponse choice;
        dispatch_sync(dispatch_get_main_queue(), ^{
            NSAlert *question = [NSAlert new];
            question.messageText = @"Guide.txt already exists";
            question.informativeText = @"Keep both files or replace the existing fixture.";
            [question addButtonWithTitle:@"Keep Both"];
            [question addButtonWithTitle:@"Replace"].hasDestructiveAction = YES;
            [question addButtonWithTitle:@"Stop"].keyEquivalent = @"\033";
            choice = [question runModal];
        });
        if (choice != NSAlertFirstButtonReturn) {
            // This probe tests how Finder retires its assigned name when the source
            // reports cancellation. Only the disposable fixture can be replaced.
            NSError *error = nil;
            if (choice == NSAlertSecondButtonReturn) {
                BOOL replaced = [[NSData dataWithContentsOfURL:existing] isEqualToData:original]
                    && [_contents writeToURL:existing options:NSDataWritingAtomic error:&error];
                NSLog(@"modern choice: Replace, fixture written: %@", replaced ? @"yes" : @"no");
                if (!replaced && !error) {
                    error = [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileWriteUnknownError userInfo:nil];
                }
            } else {
                NSLog(@"modern choice: Stop");
            }
            complete(error ?: [NSError errorWithDomain:NSCocoaErrorDomain code:NSUserCancelledError userInfo:nil]);
            NSLog(@"modern completion: canceled assigned name");
            return;
        }
        NSLog(@"modern choice: Keep Both");
    }
    NSError *error = nil;
    if (![_contents writeToURL:url options:NSDataWritingWithoutOverwriting error:&error]) {
        NSLog(@"modern write failed: %@", error);
    }
    complete(error);
    NSLog(@"modern completion: %@", error ? @"write failed" : @"wrote assigned name");
}
@end
