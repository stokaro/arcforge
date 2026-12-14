#import <AppKit/AppKit.h>

@interface FinderProbeSourceView : NSView
@end

NS_ASSUME_NONNULL_BEGIN

@interface FinderProbePromise : NSObject <NSFilePromiseProviderDelegate>
- (instancetype)initWithName:(NSString *)name contents:(NSData *)contents directory:(NSURL *)directory;
@end

NS_ASSUME_NONNULL_END
