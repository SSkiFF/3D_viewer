// Точка входа iOS-приложения: запускает Rust-раннер (winit + wgpu/Metal).
// `start_ios_app()` экспортируется из src/lib.rs и вызывает winit EventLoop
// на главном потоке UIKit.
#import <UIKit/UIKit.h>

extern void start_ios_app(void);

int main(int argc, char *argv[]) {
    (void)argc;
    (void)argv;
    @autoreleasepool {
        start_ios_app();
    }
    return 0;
}
