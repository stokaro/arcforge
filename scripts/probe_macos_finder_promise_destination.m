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
}

- (instancetype)initWithName:(NSString *)name contents:(NSData *)contents directory:(NSURL *)directory {
    self = [super init];
    if (self) {
        _name = [name copy];
        _contents = [contents copy];
        _directory = [directory URLByResolvingSymlinksInPath];
    }
    return self;
}

- (NSString *)filePromiseProvider:(NSFilePromiseProvider *)provider fileNameForType:(NSString *)type {
    (void)provider;
    (void)type;
    return _name;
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
    NSError *error = nil;
    if (![_contents writeToURL:url options:NSDataWritingWithoutOverwriting error:&error]) {
        NSLog(@"modern write failed: %@", error);
    }
    complete(error);
}
@end
