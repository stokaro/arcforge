#import <AppKit/AppKit.h>

@interface FinderProbeSourceView : NSView
@end

NS_ASSUME_NONNULL_BEGIN

@interface FinderProbePromise : NSObject <NSFilePromiseProviderDelegate>
- (instancetype)initWithName:(NSString *)name contents:(NSData *)contents
                       directory:(NSURL *)directory askAboutConflict:(BOOL)askAboutConflict
                         queue:(NSOperationQueue *)queue cancelQuietly:(BOOL)cancelQuietly;
@end

NS_ASSUME_NONNULL_END
