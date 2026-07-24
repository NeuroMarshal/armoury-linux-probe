// SPDX-License-Identifier: GPL-2.0
/* Read-only userspace bridge for ASUS DSTS. There is deliberately no DEVS. */
#include <linux/fs.h>
#include <linux/miscdevice.h>
#include <linux/module.h>
#include <linux/platform_data/x86/asus-wmi.h>
#include <linux/uaccess.h>

struct asus_wmi_dsts_query {
	__u32 device_id;
	__u32 argument;
	__u32 flags;
	__u32 status;
};

#define ASUS_WMI_DSTS_INDEXED 0x1
#define ASUS_WMI_DSTS_IOC _IOWR(0xA5, 0, struct asus_wmi_dsts_query)

static long asus_wmi_dsts_ioctl(struct file *file, unsigned int command,
				unsigned long user_argument)
{
	struct asus_wmi_dsts_query query;
	int error;

	if (command != ASUS_WMI_DSTS_IOC)
		return -ENOTTY;
	if (copy_from_user(&query, (void __user *)user_argument, sizeof(query)))
		return -EFAULT;
	if (query.flags & ~ASUS_WMI_DSTS_INDEXED)
		return -EINVAL;

	error = asus_wmi_evaluate_method(ASUS_WMI_METHODID_DSTS,
			query.device_id,
			query.flags & ASUS_WMI_DSTS_INDEXED ? query.argument : 0,
			&query.status);
	if (error)
		return error;
	if (copy_to_user((void __user *)user_argument, &query, sizeof(query)))
		return -EFAULT;
	return 0;
}

static const struct file_operations asus_wmi_dsts_fops = {
	.owner = THIS_MODULE,
	.unlocked_ioctl = asus_wmi_dsts_ioctl,
#ifdef CONFIG_COMPAT
	.compat_ioctl = asus_wmi_dsts_ioctl,
#endif
};

static struct miscdevice asus_wmi_dsts_device = {
	.minor = MISC_DYNAMIC_MINOR,
	.name = "asus-wmi-dsts",
	.fops = &asus_wmi_dsts_fops,
	.mode = 0400,
};

static int __init asus_wmi_dsts_init(void)
{
	return misc_register(&asus_wmi_dsts_device);
}

static void __exit asus_wmi_dsts_exit(void)
{
	misc_deregister(&asus_wmi_dsts_device);
}

module_init(asus_wmi_dsts_init);
module_exit(asus_wmi_dsts_exit);

MODULE_DESCRIPTION("Read-only ASUS WMI DSTS userspace bridge");
MODULE_AUTHOR("armoury-linux-probe");
MODULE_LICENSE("GPL");
MODULE_IMPORT_NS("ASUS_WMI");
