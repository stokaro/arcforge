#import "probe_macos_finder_promise_destination.h"

@implementation FinderProbeSourceView

// Used only by the deprecated drag source in the standalone Finder probe.
- (NSDragOperation)draggingSourceOperationMaskForLocal:(BOOL)local {
    return local ? NSDragOperationNone : NSDragOperationCopy | NSDragOperationGeneric;
}
@end

static NSModalResponse ask_about_conflict(BOOL batch) {
    __block NSModalResponse choice;
    dispatch_sync(dispatch_get_main_queue(), ^{
        NSAlert *question = [NSAlert new];
        question.messageText = @"Guide.txt already exists";
        question.informativeText = batch ? @"Keep both files and extract the rest, or stop this drop."
                                 : @"Keep both files or replace the existing fixture.";
        [question addButtonWithTitle:@"Keep Both"];
        if (!batch) {
            [question addButtonWithTitle:@"Replace"].hasDestructiveAction = YES;
        }
        [question addButtonWithTitle:@"Stop"].keyEquivalent = @"\033";
        choice = [question runModal];
    });
    return choice;
}

@interface FinderProbeBatch ()
- (BOOL)shouldStop;
@end

@implementation FinderProbeBatch {
    BOOL _reviewed;
    BOOL _stop;
}

- (BOOL)shouldStop {
    if (!_reviewed) {
        _stop = ask_about_conflict(YES) != NSAlertFirstButtonReturn;
        _reviewed = YES;
        NSLog(@"modern batch choice: %@", _stop ? @"Stop" : @"Keep Both");
    }
    return _stop;
}

@end

@implementation FinderProbePromise {
    NSString *_name;
    NSData *_contents;
    NSURL *_directory;
    BOOL _askAboutConflict;
    FinderProbeBatch *_batch;
    NSOperationQueue *_queue;
}

- (instancetype)initWithName:(NSString *)name contents:(NSData *)contents
                       directory:(NSURL *)directory askAboutConflict:(BOOL)askAboutConflict
                         queue:(NSOperationQueue *)queue batch:(FinderProbeBatch *)batch {
    self = [super init];
    if (self) {
        _name = [name copy];
        _contents = [contents copy];
        _directory = [directory URLByResolvingSymlinksInPath];
        _askAboutConflict = askAboutConflict;
        _batch = batch;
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
    if (_batch && [_batch shouldStop]) {
        complete([NSError errorWithDomain:NSCocoaErrorDomain code:NSUserCancelledError userInfo:nil]);
        NSLog(@"modern batch canceled: %@", url.lastPathComponent);
        return;
    }
    if (_askAboutConflict && ![url.lastPathComponent isEqual:_name]) {
        NSURL *approved = nil;
        if ([NSProcessInfo.processInfo.environment[@"FINDER_PROBE_AUTHORIZE_FOLDER"] isEqual:@"1"]) {
            __block NSURL *chosen = nil;
            dispatch_sync(dispatch_get_main_queue(), ^{
                NSOpenPanel *panel = [NSOpenPanel openPanel];
                panel.title = @"Choose the drop destination";
                panel.prompt = @"Choose Folder";
                panel.canChooseDirectories = YES;
                panel.canChooseFiles = NO;
                panel.directoryURL = _directory;
                if ([panel runModal] == NSModalResponseOK) {
                    chosen = panel.URL;
                }
            });
            if (!chosen.isFileURL || ![chosen.URLByResolvingSymlinksInPath.path isEqual:_directory.path]) {
                NSLog(@"modern choice: the selected folder was not the drop destination");
                complete([NSError errorWithDomain:NSCocoaErrorDomain code:NSUserCancelledError userInfo:nil]);
                return;
            }
            approved = chosen;
            NSLog(@"modern choice: the user selected the drop destination");
        }
        NSURL *existing = [(approved ?: _directory) URLByAppendingPathComponent:_name];
        NSData *original = [@"original bytes\n" dataUsingEncoding:NSUTF8StringEncoding];
        if (![[NSData dataWithContentsOfURL:existing] isEqualToData:original]) {
            NSLog(@"modern choice: original fixture did not match");
            complete([NSError errorWithDomain:NSCocoaErrorDomain code:NSUserCancelledError userInfo:nil]);
            return;
        }
        NSModalResponse choice = ask_about_conflict(NO);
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
