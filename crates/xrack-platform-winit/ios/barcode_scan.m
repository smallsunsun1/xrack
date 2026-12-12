#import <AVFoundation/AVFoundation.h>
#import <UIKit/UIKit.h>

typedef void (^XRackScanCompletion)(NSString *format, NSString *text, NSString *error);

static NSString *wire_format(AVMetadataObjectType type) {
    if ([type isEqualToString:AVMetadataObjectTypeAztecCode]) return @"aztec";
    if ([type isEqualToString:AVMetadataObjectTypeCode128Code]) return @"code128";
    if ([type isEqualToString:AVMetadataObjectTypeCode39Code]) return @"code39";
    if ([type isEqualToString:AVMetadataObjectTypeCode93Code]) return @"code93";
    if ([type isEqualToString:AVMetadataObjectTypeDataMatrixCode]) return @"data-matrix";
    if ([type isEqualToString:AVMetadataObjectTypeEAN13Code]) return @"ean13";
    if ([type isEqualToString:AVMetadataObjectTypeEAN8Code]) return @"ean8";
    if ([type isEqualToString:AVMetadataObjectTypePDF417Code]) return @"pdf417";
    if ([type isEqualToString:AVMetadataObjectTypeQRCode]) return @"qr";
    if ([type isEqualToString:AVMetadataObjectTypeUPCECode]) return @"upce";
    return nil;
}

@interface XRackBarcodeScanController : UIViewController <AVCaptureMetadataOutputObjectsDelegate>
@property(nonatomic, copy) XRackScanCompletion completion;
@property(nonatomic, strong) AVCaptureSession *session;
@property(nonatomic, strong) AVCaptureVideoPreviewLayer *preview;
@property(nonatomic, strong) AVCaptureDeviceRotationCoordinator *rotation;
@property(nonatomic, strong) dispatch_queue_t cameraQueue;
@property(nonatomic) BOOL opened;
@end

@implementation XRackBarcodeScanController

- (void)viewDidLoad {
    [super viewDidLoad];
    self.view.backgroundColor = UIColor.blackColor;
    self.session = [[AVCaptureSession alloc] init];
    self.cameraQueue = dispatch_queue_create("dev.xrack.barcode-camera", DISPATCH_QUEUE_SERIAL);
    self.preview = [AVCaptureVideoPreviewLayer layerWithSession:self.session];
    self.preview.videoGravity = AVLayerVideoGravityResizeAspect;
    [self.view.layer addSublayer:self.preview];

    UILabel *title = [[UILabel alloc] init];
    title.text = @"Point the camera at a barcode";
    title.textColor = UIColor.whiteColor;
    title.textAlignment = NSTextAlignmentCenter;
    title.numberOfLines = 0;
    title.font = [UIFont preferredFontForTextStyle:UIFontTextStyleHeadline];
    title.adjustsFontForContentSizeCategory = YES;
    title.backgroundColor = UIColor.blackColor;

    UIButton *cancel = [UIButton buttonWithType:UIButtonTypeSystem];
    [cancel setTitle:@"Cancel" forState:UIControlStateNormal];
    [cancel addTarget:self action:@selector(cancel) forControlEvents:UIControlEventTouchUpInside];
    cancel.tintColor = UIColor.whiteColor;
    cancel.backgroundColor = UIColor.blackColor;
    title.translatesAutoresizingMaskIntoConstraints = NO;
    cancel.translatesAutoresizingMaskIntoConstraints = NO;
    [self.view addSubview:title];
    [self.view addSubview:cancel];
    UILayoutGuide *safe = self.view.safeAreaLayoutGuide;
    [NSLayoutConstraint activateConstraints:@[
        [title.topAnchor constraintEqualToAnchor:safe.topAnchor constant:12],
        [title.leadingAnchor constraintEqualToAnchor:safe.leadingAnchor constant:16],
        [title.trailingAnchor constraintEqualToAnchor:safe.trailingAnchor constant:-16],
        [cancel.bottomAnchor constraintEqualToAnchor:safe.bottomAnchor constant:-12],
        [cancel.leadingAnchor constraintEqualToAnchor:safe.leadingAnchor constant:16],
        [cancel.trailingAnchor constraintEqualToAnchor:safe.trailingAnchor constant:-16],
        [cancel.heightAnchor constraintGreaterThanOrEqualToConstant:44],
    ]];
    [NSNotificationCenter.defaultCenter addObserver:self
        selector:@selector(sessionError:) name:AVCaptureSessionRuntimeErrorNotification object:self.session];
}

- (void)viewDidLayoutSubviews {
    [super viewDidLayoutSubviews];
    self.preview.frame = self.view.bounds;
    [self orientPreview];
}

- (void)orientPreview {
    if (!self.rotation) return;
    CGFloat angle = self.rotation.videoRotationAngleForHorizonLevelPreview;
    if ([self.preview.connection isVideoRotationAngleSupported:angle]) {
        self.preview.connection.videoRotationAngle = angle;
    }
}

- (void)viewDidAppear:(BOOL)animated {
    [super viewDidAppear:animated];
    if (self.opened || !self.completion) return;
    self.opened = YES;
    AVCaptureDevice *device = [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
    if (!device) {
        [self finishWithFormat:nil text:nil error:@"No camera is available for barcode scanning."];
        return;
    }
    self.rotation = [[AVCaptureDeviceRotationCoordinator alloc] initWithDevice:device previewLayer:self.preview];
    dispatch_async(self.cameraQueue, ^{
        NSError *error = nil;
        AVCaptureDeviceInput *input = [AVCaptureDeviceInput deviceInputWithDevice:device error:&error];
        AVCaptureMetadataOutput *output = [[AVCaptureMetadataOutput alloc] init];
        if (!input || ![self.session canAddInput:input]) {
            [self reportError:error.localizedDescription ?: @"The camera could not open."];
            return;
        }
        [self.session beginConfiguration];
        [self.session addInput:input];
        if (![self.session canAddOutput:output]) {
            [self.session commitConfiguration];
            [self reportError:@"The camera does not provide barcode metadata."];
            return;
        }
        [self.session addOutput:output];
        [self.session commitConfiguration];

        NSMutableArray<AVMetadataObjectType> *formats = [NSMutableArray array];
        for (AVMetadataObjectType type in output.availableMetadataObjectTypes) {
            if (wire_format(type)) [formats addObject:type];
        }
        if (formats.count == 0) {
            [self reportError:@"This camera does not support barcode scanning."];
            return;
        }
        [output setMetadataObjectsDelegate:self queue:dispatch_get_main_queue()];
        output.metadataObjectTypes = formats;
        [self.session startRunning];
        dispatch_async(dispatch_get_main_queue(), ^{ [self orientPreview]; });
    });
}

- (void)captureOutput:(AVCaptureOutput *)output
        didOutputMetadataObjects:(NSArray<__kindof AVMetadataObject *> *)objects
        fromConnection:(AVCaptureConnection *)connection {
    (void)output;
    (void)connection;
    for (AVMetadataObject *object in objects) {
        if (![object isKindOfClass:AVMetadataMachineReadableCodeObject.class]) continue;
        NSString *format = wire_format(object.type);
        NSString *text = ((AVMetadataMachineReadableCodeObject *)object).stringValue;
        if (!format || !text.length) continue;
        [self finishWithFormat:format text:text error:nil];
        break;
    }
}

- (void)reportError:(NSString *)message {
    dispatch_async(dispatch_get_main_queue(), ^{
        [self finishWithFormat:nil text:nil error:message];
    });
}

- (void)sessionError:(NSNotification *)event {
    NSError *error = event.userInfo[AVCaptureSessionErrorKey];
    [self reportError:error.localizedDescription ?: @"The camera stopped."];
}

- (void)viewDidDisappear:(BOOL)animated {
    [super viewDidDisappear:animated];
    [self cancel];
}

- (void)cancel {
    [self finishWithFormat:nil text:nil error:nil];
}

- (void)finishWithFormat:(NSString *)format text:(NSString *)text error:(NSString *)error {
    XRackScanCompletion reply = self.completion;
    if (!reply) return;
    self.completion = nil;
    dispatch_async(self.cameraQueue, ^{
        if (self.session.isRunning) [self.session stopRunning];
        dispatch_async(dispatch_get_main_queue(), ^{ reply(format, text, error); });
    });
}

- (void)dealloc {
    [NSNotificationCenter.defaultCenter removeObserver:self];
}

@end

int xrack_ios_barcode_camera_available(void) {
    return [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo] != nil;
}

UIViewController *xrack_ios_barcode_scanner_create(XRackScanCompletion completion) NS_RETURNS_RETAINED;
UIViewController *xrack_ios_barcode_scanner_create(XRackScanCompletion completion) {
    XRackBarcodeScanController *controller = [[XRackBarcodeScanController alloc] init];
    controller.modalPresentationStyle = UIModalPresentationFullScreen;
    controller.completion = completion;
    return controller;
}
