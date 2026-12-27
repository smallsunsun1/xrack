// Optional NGX bridge. The SDK and vendor runtime stay outside XRack.
#include <vulkan/vulkan.h>
#include <nvsdk_ngx_helpers_vk.h>
#include <cstdint>
#include <mutex>
#include <cstdio>
#include <cstring>
#include <new>

#ifdef _WIN32
#define XR_EXPORT extern "C" __declspec(dllexport)
#else
#define XR_EXPORT extern "C" __attribute__((visibility("default")))
#endif

namespace {
struct Extensions {
    const char* const* instance;
    const char* const* device;
    uint32_t instance_count, device_count;
};

bool supports(const char* const* enabled,uint32_t count,const VkExtensionProperties* needed,uint32_t n) {
    if (n && !needed) return false;
    for (uint32_t i=0;i<n;i++) {
        uint32_t j=0;
        while (j<count && std::strcmp(needed[i].extensionName,enabled[j])) ++j;
        if (j==count) {
            std::fprintf(stderr,"XRack NGX missing Vulkan extension %s\n", needed[i].extensionName);
            return false;
        }
    }
    return true;
}

bool requirements(VkInstance instance,VkPhysicalDevice physical,const wchar_t* directory,const Extensions& extensions) {
    NVSDK_NGX_FeatureDiscoveryInfo info{};
    info.SDKVersion=NVSDK_NGX_Version_API;
    info.FeatureID=NVSDK_NGX_Feature_SuperSampling;
    info.Identifier.IdentifierType=NVSDK_NGX_Application_Identifier_Type_Project_Id;
    info.Identifier.v.ProjectDesc={XRACK_NGX_ID,NVSDK_NGX_ENGINE_TYPE_CUSTOM,"XRack"};
    info.ApplicationDataPath=directory;
    NVSDK_NGX_FeatureRequirement requirement{};
    if (NVSDK_NGX_FAILED(NVSDK_NGX_VULKAN_GetFeatureRequirements(instance,physical,&info,&requirement))
        || requirement.FeatureSupported!=0) return false;
    uint32_t count=0;
    VkExtensionProperties* required=nullptr;
    if (NVSDK_NGX_FAILED(NVSDK_NGX_VULKAN_GetFeatureInstanceExtensionRequirements(&info,&count,&required))
        || !supports(extensions.instance,extensions.instance_count,required,count)) return false;
    return NVSDK_NGX_SUCCEED(NVSDK_NGX_VULKAN_GetFeatureDeviceExtensionRequirements(
        instance,physical,&info,&count,&required)) && supports(extensions.device,extensions.device_count,required,count);
}

struct Image {
    VkImage image;
    VkImageView view;
};
struct Frame {
    VkCommandBuffer command;
    Image color, depth, motion, output;
    uint32_t width, height, out_width, out_height;
    float jitter_x, jitter_y;
    uint32_t reset, reverse;
};
static_assert(sizeof(Frame) == 104);
struct Context {
    VkDevice device;
    NVSDK_NGX_Parameter* parameters;
    NVSDK_NGX_Handle* feature;
    uint32_t width, height, out_width, out_height, reverse;
};
std::mutex gate;
// The NGX capability parameter block and init/shutdown are process-wide.
bool in_use = false;

auto resource(Image image, VkFormat format, uint32_t w, uint32_t h, bool writable=false) {
    VkImageSubresourceRange range{VK_IMAGE_ASPECT_COLOR_BIT,0,1,0,1};
    return NVSDK_NGX_Create_ImageView_Resource_VK(image.view,image.image,range,format,w,h,writable);
}
} // namespace

XR_EXPORT void* xrack_dlss_start_v1(VkInstance instance, VkPhysicalDevice physical, VkDevice device,
                                    const wchar_t* data_dir, const Extensions* extensions) {
    std::lock_guard<std::mutex> lock(gate);
    if (in_use || !device || !physical || !instance || !data_dir) return nullptr;
    if (!extensions || !requirements(instance,physical,data_dir,*extensions)) return nullptr;
    auto* state = new(std::nothrow) Context{};
    if (!state) return nullptr;
    state->device = device;
    auto rc = NVSDK_NGX_VULKAN_Init_with_ProjectID(XRACK_NGX_ID, NVSDK_NGX_ENGINE_TYPE_CUSTOM,
        "XRack",data_dir,instance,physical,device,vkGetInstanceProcAddr,vkGetDeviceProcAddr);
    if (NVSDK_NGX_FAILED(rc)) {
        delete state;
        return nullptr;
    }
    int available = 0;
    if (NVSDK_NGX_FAILED(NVSDK_NGX_VULKAN_GetCapabilityParameters(&state->parameters))
        || NVSDK_NGX_FAILED(NVSDK_NGX_Parameter_GetI(state->parameters,
            NVSDK_NGX_Parameter_SuperSampling_Available,&available)) || !available) {
        if (state->parameters) NVSDK_NGX_VULKAN_DestroyParameters(state->parameters);
        NVSDK_NGX_VULKAN_Shutdown1(device);
        delete state;
        return nullptr;
    }
    in_use = true;
    return state;
}

XR_EXPORT int xrack_dlss_record_v1(void* handle,const Frame* f) {
    std::lock_guard<std::mutex> lock(gate);
    auto* state = static_cast<Context*>(handle);
    if (!state || !f || !f->command) return 0;
    if (!state->feature) {
        NVSDK_NGX_DLSS_Create_Params create{};
        create.Feature.InWidth=f->width;
        create.Feature.InHeight=f->height;
        create.Feature.InTargetWidth=f->out_width;
        create.Feature.InTargetHeight=f->out_height;
        create.Feature.InPerfQualityValue=NVSDK_NGX_PerfQuality_Value_MaxQuality;
        create.InFeatureCreateFlags=NVSDK_NGX_DLSS_Feature_Flags_IsHDR |
            NVSDK_NGX_DLSS_Feature_Flags_MVLowRes | NVSDK_NGX_DLSS_Feature_Flags_AutoExposure;
        if (f->reverse) create.InFeatureCreateFlags |= NVSDK_NGX_DLSS_Feature_Flags_DepthInverted;
        auto result=NGX_VULKAN_CREATE_DLSS_EXT1(state->device,f->command,1,1,&state->feature,
            state->parameters,&create);
        if (NVSDK_NGX_FAILED(result) || !state->feature) return 0;
        state->width=f->width;
        state->height=f->height;
        state->out_width=f->out_width;
        state->out_height=f->out_height;
        state->reverse=f->reverse;
    }
    if (state->width!=f->width || state->height!=f->height || state->out_width!=f->out_width
        || state->out_height!=f->out_height || state->reverse!=f->reverse) return 0;
    auto color = resource(f->color,VK_FORMAT_R16G16B16A16_SFLOAT,f->width,f->height);
    auto depth = resource(f->depth,VK_FORMAT_R32_SFLOAT,f->width,f->height);
    auto motion = resource(f->motion,VK_FORMAT_R16G16_SFLOAT,f->width,f->height);
    auto output = resource(f->output,VK_FORMAT_R16G16B16A16_SFLOAT,f->out_width,f->out_height,true);
    NVSDK_NGX_VK_DLSS_Eval_Params eval{};
    eval.Feature.pInColor=&color;
    eval.Feature.pInOutput=&output;
    eval.pInDepth=&depth;
    eval.pInMotionVectors=&motion;
    eval.InMVScaleX=1.0f;
    eval.InMVScaleY=1.0f;
    eval.InJitterOffsetX=f->jitter_x;
    eval.InJitterOffsetY=f->jitter_y;
    eval.InPreExposure=1.0f;
    eval.InExposureScale=1.0f;
    eval.InRenderSubrectDimensions={f->width,f->height};
    eval.InReset=f->reset!=0;
    return NVSDK_NGX_SUCCEED(NGX_VULKAN_EVALUATE_DLSS_EXT(
        f->command,state->feature,state->parameters,&eval)) ? 1 : 0;
}

XR_EXPORT void xrack_dlss_stop_v1(void* handle) {
    std::lock_guard<std::mutex> lock(gate);
    auto* state = static_cast<Context*>(handle);
    if (!state) return;
    if (state->feature) NVSDK_NGX_VULKAN_ReleaseFeature(state->feature);
    NVSDK_NGX_VULKAN_DestroyParameters(state->parameters);
    NVSDK_NGX_VULKAN_Shutdown1(state->device);
    delete state;
    in_use=false;
}
